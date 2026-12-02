//! Windows 随包 iperf3 释放（对齐 C# `IperfBinary`）。
//!
//! 两个文件必须同目录：`iperf3.exe` 依赖 `cygwin1.dll`。首次启动 Iperf
//! 服务器时释放到 `<exe 目录>/iperf3/`，之后直接复用；非 Windows 或释放
//! 失败返回 `None`，由引擎回退 exe 目录 / PATH。许可证见
//! `assets/iperf3/LICENSE`（BSD-3-Clause）。

use std::path::{Path, PathBuf};

const IPERF3_EXE: &[u8] = include_bytes!("../assets/iperf3/iperf3.exe");
const CYGWIN1_DLL: &[u8] = include_bytes!("../assets/iperf3/cygwin1.dll");

/// 非 Windows 返回 `None`；Windows 上释放到 `current_exe` 同级目录。
pub fn locate() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let base = std::env::current_exe().ok()?.parent()?.to_path_buf();
    locate_in(&base)
}

/// 在 `base/iperf3/` 下确保二进制存在（测试与 `locate` 共用）。
pub fn locate_in(base: &Path) -> Option<PathBuf> {
    let dir = base.join("iperf3");
    let exe = dir.join("iperf3.exe");
    if exe.is_file() {
        return Some(exe);
    }

    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&exe, IPERF3_EXE).ok()?;
    std::fs::write(dir.join("cygwin1.dll"), CYGWIN1_DLL).ok()?;
    Some(exe)
}

#[cfg(test)]
mod tests {
    use super::locate_in;

    #[test]
    fn extracts_bundled_binaries() {
        let dir =
            std::env::temp_dir().join(format!("comtool-iperf-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let exe = locate_in(&dir).expect("应释放捆绑的 iperf3.exe");
        assert_eq!(exe.file_name().unwrap(), "iperf3.exe");

        let meta = std::fs::metadata(&exe).unwrap();
        assert!(meta.len() > 100 * 1024, "iperf3.exe 过小: {}", meta.len());
        let dll = dir.join("iperf3").join("cygwin1.dll");
        assert!(dll.is_file(), "缺少 cygwin1.dll");

        // 第二次调用复用已释放的文件。
        assert_eq!(locate_in(&dir), Some(exe));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
