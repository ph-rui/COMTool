//! Windows 剪贴板直写 `CF_RTF` + `CF_UNICODETEXT`（C# `Win32RtfClipboard`）。
//!
//! egui/eframe 的 `Context::copy_text` 只能写纯文本；RTF 必须直连 Win32。
//! 不新增依赖：`user32`/`kernel32` 通过 `#[link]` 声明，与 `event_log`
//! 直接用 `GetLocalTime` 的做法一致。
//!
//! `CF_RTF` 规范要求 ANSI 字节；[`crate::term_rtf`] 产出纯 ASCII，因此
//! 直接按原字符写入即可。非 Windows 平台返回 `false`，调用方退回纯文本。

/// 当前平台是否支持写入 RTF 剪贴板。
pub const SUPPORTED: bool = cfg!(windows);

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    const CF_UNICODETEXT: u32 = 13;
    const CF_RTF: u32 = 0x0305; // 预注册 "Rich Text Format"
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn EmptyClipboard() -> i32;
        fn CloseClipboard() -> i32;
        fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
        fn GlobalFree(mem: *mut c_void) -> *mut c_void;
    }

    /// 分配可移动全局内存并写入字节；成功后所有权交系统。
    unsafe fn set_data(format: u32, bytes: &[u8]) -> bool {
        let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if mem.is_null() {
            return false;
        }
        let ptr = unsafe { GlobalLock(mem) };
        if ptr.is_null() {
            unsafe { GlobalFree(mem) };
            return false;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
            GlobalUnlock(mem);
        }
        if unsafe { SetClipboardData(format, mem) }.is_null() {
            unsafe { GlobalFree(mem) };
            return false;
        }
        true
    }

    pub fn set_rtf_and_text(rtf: &str, plain: &str) -> bool {
        // CF_RTF 按 ANSI 解码；非 ASCII 会被读取方截断，直接放弃走纯文本。
        if !rtf.is_ascii() {
            return false;
        }
        let mut rtf_bytes = rtf.as_bytes().to_vec();
        rtf_bytes.push(0);
        let mut text_bytes: Vec<u8> = plain
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        text_bytes.extend_from_slice(&[0, 0]);

        // 剪贴板可能被其他进程短暂占用；短暂重试后放弃。
        unsafe {
            let mut opened = false;
            for _ in 0..5 {
                if OpenClipboard(std::ptr::null_mut()) != 0 {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            if !opened {
                return false;
            }
            let ok = EmptyClipboard() != 0
                && set_data(CF_UNICODETEXT, &text_bytes)
                && set_data(CF_RTF, &rtf_bytes);
            CloseClipboard();
            ok
        }
    }
}

#[cfg(windows)]
pub use imp::set_rtf_and_text;

#[cfg(not(windows))]
pub fn set_rtf_and_text(_rtf: &str, _plain: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_flag_matches_platform() {
        assert_eq!(SUPPORTED, cfg!(windows));
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_writer_reports_failure() {
        assert!(!set_rtf_and_text("{\\rtf1}", "plain"));
    }
}
