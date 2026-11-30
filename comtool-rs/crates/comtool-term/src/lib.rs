//! comtool-term：终端仿真核心（headless 可测，不依赖 UI）。
//!
//! - `term`：alacritty_terminal 封装（write/resize/scroll/可见区快照）
//! - `fontmap`：系统字体解析（主字体 + CJK 回退链）
//! - `cjk`：宽字形 ink 垂直居中算法（移植 C# r67.12 已验证公式）
//! - `keys`：按键 → xterm 字节序列（纯函数）
//! - `draw`：可见区 → FrameDraw（UI 与 CPU 自检光栅共用）
//! - `selftest`：raw4 真实流回放 + 像素测量判据

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
