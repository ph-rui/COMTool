//! comtool-term：终端仿真核心（headless 可测，不依赖 UI）。
//!
//! - `term`：alacritty_terminal 封装（write/resize/scroll/可见区快照/颜色解析）
//! - `keys`：按键 → xterm 字节序列（纯函数）
//! - `selftest`：raw4 真实字节流内嵌数据与解码
//! - `fontmap`：字体加载与按字符选字（主字体 + CJK 回退链）
//! - `cjk`：CJK 宽字符 ink 居中算法（与 C# WideGlyphVerticalOffset 同式）
//! - `draw`：FrameDraw 帧模型 + CPU 光栅化（像素自检基准）
//! - `highlight`：六套语法高亮方案与规则引擎

pub mod cjk;
pub mod draw;
pub mod fontmap;
pub mod highlight;
pub mod keys;
pub mod lcd;
pub mod selftest;
pub mod term;

pub use cjk::{CjkOffset, ink_center_em};
pub use draw::{FrameDraw, GlyphDraw, RasterMetrics, build_frame, rasterize};
pub use fontmap::{DEFAULT_SIZE_PX, FontKey, FontMetrics, FontSet};
pub use highlight::{HighlightScheme, HighlightSpan, PALETTE, find_spans};
pub use keys::{Key, Modifiers, key_to_bytes};
pub use lcd::{LcdMask, compose, rasterize_mask};
pub use selftest::{
    CjkState, EXPECTED_LEN, RowMetric, SPLIT_AT, measure_rows, raw4_bytes, replay_raw4,
};
pub use term::{CellInfo, CursorState, SearchMatch, Term};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
