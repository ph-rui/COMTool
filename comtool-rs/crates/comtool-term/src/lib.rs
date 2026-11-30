//! comtool-term：终端仿真核心（headless 可测，不依赖 UI）。
//!
//! - `term`：alacritty_terminal 封装（write/resize/scroll/可见区快照/颜色解析）
//! - `keys`：按键 → xterm 字节序列（纯函数）
//! - `selftest`：raw4 真实字节流内嵌数据与解码
//! M1.3 增加 `fontmap` / `cjk` / `draw`（CJK ink 居中 + FrameDraw + CPU 光栅）。

pub mod keys;
pub mod selftest;
pub mod term;

pub use keys::{key_to_bytes, Key, Modifiers};
pub use selftest::{raw4_bytes, EXPECTED_LEN, SPLIT_AT};
pub use term::{CellInfo, CursorState, Term};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
