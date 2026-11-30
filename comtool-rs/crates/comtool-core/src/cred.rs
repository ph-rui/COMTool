//! 凭据加解密。
//!
//! Windows：与 C# 版 `ProtectedData`（CurrentUser、无 entropy、UI_FORBIDDEN）
//! 完全同参调用 CryptProtectData / CryptUnprotectData，双向兼容。
//! 非 Windows：返回 Err（M1 Linux 开发环境不存密码）。

use base64::Engine;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CredError {
    #[error("base64 decode failed: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("DPAPI operation failed")]
    Dpapi,
    #[error("credential protection not supported on this platform")]
    NotSupported,
}

pub fn decrypt_password(b64: &str) -> Result<String, CredError> {
    if b64.is_empty() {
        return Ok(String::new());
    }
    let blob = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(CredError::Base64)?;
    protect_op(&blob, true)
        .map(|v| String::from_utf8_lossy(&v).into_owned())
}

pub fn encrypt_password(plain: &str) -> Result<String, CredError> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    let blob = protect_op(plain.as_bytes(), false)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(blob))
}

#[cfg(windows)]
fn protect_op(data: &[u8], unprotect: bool) -> Result<Vec<u8>, CredError> {
    use std::os::raw::{c_char, c_ulong, c_void};

    #[repr(C)]
    struct Cryptoidata {
        cb_data: c_ulong,
        pb_data: *mut c_void,
        pv_reserved: *mut c_void,
        pfdw_reserved: *mut c_void,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: c_ulong = 0x1;

    // edition 2024: extern 块须显式 unsafe；crypt32 在测试二进制里不会由
    // 其他依赖间接引入，显式声明链接库。
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data_in: *const Cryptoidata,
            data_descr: *mut c_char,
            entropy: *mut Cryptoidata,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: c_ulong,
            data_out: *mut *mut Cryptoidata,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const Cryptoidata,
            data_descr: *mut *mut c_char,
            entropy: *mut Cryptoidata,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: c_ulong,
            data_out: *mut *mut Cryptoidata,
        ) -> i32;
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    let src = Cryptoidata {
        cb_data: data.len() as c_ulong,
        pb_data: data.as_ptr() as *mut c_void,
        pv_reserved: std::ptr::null_mut(),
        pfdw_reserved: std::ptr::null_mut(),
    };
    let mut out: *mut Cryptoidata = std::ptr::null_mut();
    let ok = if unprotect {
        unsafe {
            CryptUnprotectData(
                &src,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    } else {
        unsafe {
            CryptProtectData(
                &src,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.is_null() {
        return Err(CredError::Dpapi);
    }
    let mut out_ptr = out;
    loop {
        unsafe {
            let b = &*out_ptr;
            if b.pb_data.is_null() || b.cb_data == 0 {
                break;
            }
            let bytes = std::slice::from_raw_parts(b.pb_data as *const u8, b.cb_data as usize)
                .to_vec();
            LocalFree(b.pb_data);
            return Ok(bytes);
        }
    }
    Err(CredError::Dpapi)
}

#[cfg(not(windows))]
fn protect_op(_data: &[u8], _unprotect: bool) -> Result<Vec<u8>, CredError> {
    Err(CredError::NotSupported)
}

/// SSH 会话明文密码解析（T8）。
/// Windows：DPAPI 解密（与 C# 版双向兼容）；
/// 非 Windows：本机无 DPAPI，passwd_enc 按明文原样使用（仅开发环境）。
pub fn resolve_session_password(s: &crate::SshSession) -> Result<String, CredError> {
    if s.passwd_enc.trim().is_empty() {
        return Ok(String::new());
    }
    if cfg!(windows) {
        decrypt_password(&s.passwd_enc)
    } else {
        Ok(s.passwd_enc.clone())
    }
}

/// 明文密码写入会话 passwd_enc 字段（T8）。
/// Windows：DPAPI 加密；非 Windows：明文存储（仅开发环境，勿将
/// Linux 下生成的配置带到 Windows 使用）。
pub fn store_session_password(s: &mut crate::SshSession, plain: &str) -> Result<(), CredError> {
    if plain.trim().is_empty() {
        s.passwd_enc = String::new();
        return Ok(());
    }
    if cfg!(windows) {
        s.passwd_enc = encrypt_password(plain)?;
    } else {
        s.passwd_enc = plain.to_string();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sess() -> crate::SshSession {
        crate::SshSession {
            key: String::new(),
            host: "h".into(),
            port: 22,
            user: "u".into(),
            alias: String::new(),
            ssh_key: String::new(),
            passwd_enc: String::new(),
            monitor: false,
            updated: 0,
            extra: Default::default(),
        }
    }

    #[test]
    fn empty_password_clears_field() {
        let mut s = sess();
        store_session_password(&mut s, "  ").unwrap();
        assert!(s.passwd_enc.is_empty());
        assert_eq!(resolve_session_password(&s).unwrap(), "");
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_plain_roundtrip() {
        // 非 Windows 无 DPAPI：store/resolve 明文往返（开发环境约定）
        let mut s = sess();
        store_session_password(&mut s, "abc").unwrap();
        assert_eq!(s.passwd_enc, "abc");
        assert_eq!(resolve_session_password(&s).unwrap(), "abc");
    }
}
