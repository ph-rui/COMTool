//! `--selftest-rtf`：Windows 剪贴板 `CF_RTF` 写入/回读自检（不开窗口）。
//!
//! 与生产同路径（[`crate::term_clipboard::set_rtf_and_text`]）写入，再经
//! `GetClipboardData(0x0305)` 按 ANSI 字节回读，验证 Word/WordPad 等标准
//! 读取方能拿到完整 RTF；同时校验 `CF_UNICODETEXT` 纯文本兜底。
//! 结果写事件日志（`run.log`），退出码 0 通过 / 2 失败。

use crate::event_log;

/// 运行自检并返回进程退出码。
pub fn run() -> i32 {
    let log_path = comtool_core::config::config_file()
        .parent()
        .map(|dir| dir.join("run.log"))
        .unwrap_or_else(|| std::path::PathBuf::from("run.log"));
    event_log::init(log_path);

    #[cfg(not(windows))]
    {
        event_log::log("[SelfTest] rtf: 跳过（仅 Windows 支持 CF_RTF）");
        0
    }
    #[cfg(windows)]
    {
        imp::run()
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use crate::event_log;

    const CF_UNICODETEXT: u32 = 13;
    const CF_RTF: u32 = 0x0305;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
        fn GlobalSize(mem: *mut c_void) -> usize;
    }

    fn read_clipboard(format: u32) -> Option<Vec<u8>> {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let handle = GetClipboardData(format);
            let out = if handle.is_null() {
                None
            } else {
                let ptr = GlobalLock(handle);
                if ptr.is_null() {
                    None
                } else {
                    let len = GlobalSize(handle);
                    let mut data = vec![0u8; len];
                    std::ptr::copy_nonoverlapping(ptr.cast::<u8>(), data.as_mut_ptr(), len);
                    GlobalUnlock(handle);
                    Some(data)
                }
            };
            CloseClipboard();
            out
        }
    }

    pub fn run() -> i32 {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let marker = format!("RUST-RTF-{stamp}");
        let rtf = format!("{{\\rtf1\\ansi{{\\colortbl ;\\red255\\green0\\blue0;}}{marker}\\par}}");

        let write_ok = crate::term_clipboard::set_rtf_and_text(&rtf, &marker);
        let rtf_read = read_clipboard(CF_RTF);
        let text_read = read_clipboard(CF_UNICODETEXT);

        let rtf_match = rtf_read
            .as_deref()
            .map(|bytes| bytes.strip_suffix(&[0]).unwrap_or(bytes) == rtf.as_bytes())
            .unwrap_or(false);
        let text_match = text_read
            .as_deref()
            .map(|bytes| {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|u| *u != 0)
                    .collect();
                String::from_utf16(&units).ok().as_deref() == Some(marker.as_str())
            })
            .unwrap_or(false);
        event_log::log(&format!(
            "[SelfTest] rtf: write={write_ok} rtf_len={} rtf_match={rtf_match} text_match={text_match}",
            rtf.len()
        ));
        if write_ok && rtf_match && text_match {
            0
        } else {
            2
        }
    }
}
