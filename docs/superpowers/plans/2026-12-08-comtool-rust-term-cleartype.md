# 终端子像素抗锯齿（ClearType）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把终端网格的单色字形改成 3×1 子像素掩码渲染，使彩边方向与墨量接近 C# 的 ClearType，同时保持 UI 文本与回退路径不变。

**Architecture:** `comtool-term` 生成覆盖率掩码并按前景/背景合成不透明位图；`comtool-app` 用单张 RGBA 图集缓存位图，终端视口逐字格追加纹理四边形，一次提交一张 Mesh。缺轮廓字形、图集满或单帧预算超出时逐字回退现有 `painter.galley`。

**Tech Stack:** Rust 2021、egui/eframe 0.37（epaint `ColorImage`/`TextureHandle::set_partial`/`Mesh`）、ab_glyph、image。

**Spec:** `docs/superpowers/specs/2026-12-08-comtool-rust-term-cleartype-design.md`

## Global Constraints

- 不新增 Rust 依赖；`config.json` 与 C# 双向兼容。
- 子像素抗锯齿只用于终端网格；侧栏、按钮、对话框保持 egui 灰度抗锯齿。
- 不接 DirectWrite 掩码，不改 egui/epaint/egui_glow 源码或版本，不 fork。
- 每个任务结束：`cargo test --workspace` 全绿、`cargo clippy --workspace --all-targets -- -D warnings` 无告警；cargo 加 `--offline`，`export PATH="$HOME/.cargo/bin:$PATH"`。
- 提交前缀只用 `feat|fix|test|docs(rust)`；不运行 `cargo fmt --all`。
- `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md` 保持未跟踪，不提交。
- 不在 VM 上终止用户正在运行的进程；只在会话 2 启动临时实例并按 PID 结束自己启动的进程。
- 中文文档用陈述句，术语统一：掩码（mask）、位图（bitmap）、图集（atlas）、相位（phase）。

## Review Focus

| 输入/条件 | 合理预期 | 归属任务与测试 |
|---|---|---|
| 非整数 `pixels_per_point`（1.25/1.5）且笔位置带小数 | 四边形落在整数设备像素，彩边不错位、字距均匀 | 任务 4：`quad_lands_on_integer_device_pixels`、`quad_maps_device_pixels_to_logical_points` |
| 图集接近满或单帧新字形超过 1024 | 不 panic、不卡死；本帧回退灰度，下一帧补齐 | 任务 3：`frame_budget_returns_none_then_recovers`、`begin_frame_clears_a_full_atlas` |
| 查找命中行（背景为浅黄/橙色）上的字形 | 字形周围不出现单元格底色的异色方块 | 任务 4：`find_highlight_bg_wins_over_cell_bg` |
| `W`、`l` 等贴边字形 ink 超出单元格 | 不按单元格裁剪，笔画不被切 | 任务 4：`quad_keeps_overhanging_ink` |
| `COMTOOL_RS_LCD=0` | 绘制结果与当前构建一致，不出现纹理 Mesh | 任务 4：`lcd_off_emits_no_lcd_mesh` |

---

### Task 1: 掩码生成与合成 `comtool-term::lcd`

**Files:**
- Create: `comtool-rs/crates/comtool-term/src/lcd.rs`
- Modify: `comtool-rs/crates/comtool-term/src/lib.rs`
- Test: `comtool-rs/crates/comtool-term/src/lcd.rs`（模块内 `#[cfg(test)]`）

**Interfaces:**
- Consumes: `ab_glyph::{Font, FontRef, GlyphId, ScaleFont, point}`；字体 fixture `../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf`。
- Produces:
  ```rust
  pub struct LcdMask {
      pub left: i32, pub top: i32,
      pub width: u16, pub height: u16,
      pub cov: Vec<u8>, // width*height*3，R/G/B 覆盖率
  }
  pub fn rasterize_mask(font: &ab_glyph::FontRef<'_>, ch: char, size_px: f32, phase: (f32, f32)) -> Option<LcdMask>;
  pub fn compose(mask: &LcdMask, fg: u32, bg: u32) -> Vec<u8>; // width*height*4 RGBA8，alpha=255
  ```
- 掩码坐标：`left`/`top` 是位图左上角相对**笔位置**（phase 所在的设备像素原点）的整数像素偏移。
- `px_size` 是设备像素字号；`phase.0/1` 是笔位置相对整数设备像素的小数部分，取值 `[0,1)`。

- [x] **Step 1: 写失败的测试**

在 `lcd.rs` 末尾写 `#[cfg(test)] mod tests`：

```rust
const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"),
    "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf");

fn fixture_bytes() -> Option<Vec<u8>> {
    std::fs::read(FIXTURE).ok()
}

#[test]
fn lcd_mask_has_blue_left_edge_and_red_right_edge() {
    let Some(data) = fixture_bytes() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let m = rasterize_mask(&font, 'l', 14.5, (0.0, 0.0)).expect("'l' 应有轮廓");
    assert_eq!(m.cov.len(), m.width as usize * m.height as usize * 3);
    let g = |x: u16, y: u16| m.cov[(y as usize * m.width as usize + x as usize) * 3 + 1];
    let cols: Vec<u16> = (0..m.width).filter(|&x| (0..m.height).any(|y| g(x, y) > 64)).collect();
    let (first, last) = (*cols.first().unwrap(), *cols.last().unwrap());
    let edge = |x: u16| {
        let (mut r, mut b, mut n) = (0u32, 0u32, 0u32);
        for y in 0..m.height {
            if g(x, y) > 64 {
                let i = (y as usize * m.width as usize + x as usize) * 3;
                r += m.cov[i] as u32; b += m.cov[i + 2] as u32; n += 1;
            }
        }
        (r / n, b / n)
    };
    let (r0, b0) = edge(first);
    assert!(b0 > r0 + 10, "左缘应偏蓝: R={r0} B={b0}");
    let (r1, b1) = edge(last);
    assert!(r1 > b1 + 10, "右缘应偏红: R={r1} B={b1}");
}

#[test]
fn phase_moves_ink_by_about_half_a_pixel() {
    let Some(data) = fixture_bytes() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let centroid = |phase: f32| {
        let m = rasterize_mask(&font, 'l', 14.5, (phase, 0.0)).unwrap();
        let (mut sum, mut w) = (0.0f32, 0.0f32);
        for y in 0..m.height {
            for x in 0..m.width {
                let c = m.cov[(y as usize * m.width as usize + x as usize) * 3 + 1] as f32;
                sum += (m.left as f32 + x as f32 + 0.5) * c; w += c;
            }
        }
        sum / w
    };
    let d = centroid(0.5) - centroid(0.0);
    assert!(d > 0.25 && d < 0.75, "0.5px 相位应右移约半像素，实际 {d}");
}

#[test]
fn compose_maps_coverage_endpoints() {
    let mask = LcdMask { left: 0, top: 0, width: 2, height: 1,
        cov: vec![0, 0, 0, 255, 255, 255] };
    let out = compose(&mask, 0xecec_ec, 0x1c1c_1c);
    assert_eq!(&out[0..4], &[28, 28, 28, 255]);
    assert_eq!(&out[4..8], &[236, 236, 236, 255]);
}

#[test]
fn compose_midpoint_stays_between_exact_endpoints() {
    let mask = LcdMask { left: 0, top: 0, width: 1, height: 1, cov: vec![128, 128, 128] };
    let out = compose(&mask, 0xecec_ec, 0x1c1c_1c);
    for c in 0..3 {
        assert!(out[c] > 28 && out[c] < 236, "通道 {c} = {}", out[c]);
        assert!((out[c] as i32 - 132).abs() <= 3, "128 覆盖率应接近中点，得 {}", out[c]);
    }
    assert_eq!(out[3], 255);
}

#[test]
fn space_and_unknown_glyph_return_none() {
    let Some(data) = fixture_bytes() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    assert!(rasterize_mask(&font, ' ', 14.5, (0.0, 0.0)).is_none());
    assert!(rasterize_mask(&font, '\u{10ffff}', 14.5, (0.0, 0.0)).is_none());
}

#[test]
fn mask_keeps_the_raw_ink_mass() {
    // 1-2-1 滤波和 3×3 降采样保持总覆盖率。输出网格若漏掉滤波溢出的
    // 左右列（左缘蓝边、右缘红边所在的像素），墨量会明显偏小。
    let Some(data) = fixture_bytes() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    for (ch, phase) in [('K', (0.944, 0.0)), ('l', (0.0, 0.0)), ('m', (0.5, 0.25))] {
        let m = rasterize_mask(&font, ch, 14.5, phase).unwrap();
        // 反解 transfer t = 2c - c²，得到原始覆盖率 c。
        let mut mask_mass = 0.0f64;
        for px in m.cov.chunks_exact(3) {
            for &v in px {
                let t = v as f64 / 255.0;
                mask_mass += (1.0 - (1.0 - t).max(0.0).sqrt()) / 3.0;
            }
        }
        // 原始 3× 采样总量 / 9 等于上面的掩码总量。
        let scale = font.height_unscaled() / font.units_per_em().unwrap_or(1000.0) * 14.5 * 3.0;
        let position = ab_glyph::point(phase.0 * 3.0, phase.1 * 3.0);
        let outlined = font.outline_glyph(font.glyph_id(ch).with_scale_and_position(scale, position)).unwrap();
        let mut raw = 0.0f64;
        outlined.draw(|_, _, cov| raw += cov.clamp(0.0, 1.0) as f64);
        let expect = raw / 9.0;
        assert!((mask_mass - expect).abs() <= expect * 0.02,
            "{ch} 墨量 {mask_mass:.4} 应接近 {expect:.4}");
    }
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-term lcd --offline`
Expected: 编译失败，`rasterize_mask` / `compose` / `LcdMask` 未定义。

- [x] **Step 3: 实现 `lcd.rs`**

算法（签名与测试不决定这些细节）：

1. `fn px_scale(font: &FontRef<'_>, size_px: f32) -> f32`：`size_px * font.height_unscaled() / font.units_per_em()`，与 `draw.rs::rasterize` 同一口径。
2. 取 `font.glyph_id(ch)`，`0` 返回 `None`；`with_scale_and_position(px_scale*3.0, point(phase.0*3.0, phase.1*3.0))`，`font.outline_glyph(...)` 为 `None` 返回 `None`。
3. `b = outlined.px_bounds()`（3× 网格，整数、已含笔位置）。空 bounds 返回 `None`。
4. 输出网格：1-2-1 滤波会把墨迹左右各扩散一列，这一列可能落在相邻设备像素里（左缘蓝边、右缘红边正来自它），因此网格左右各多带一个设备像素：`left = (b.min.x - 1).div_euclid(3)`，`right = b.max.x.div_euclid(3)`，`width = right - left + 1`；`top = b.min.y.div_euclid(3)`，`height` 同理（纵向不滤波，不需要外扩）。
5. 高分辨率缓冲与网格一一对应：`hi_left = left*3`，`hi_top = top*3`，`hi_w = width*3`，`hi_h = height*3`；`outlined.draw` 的每个 `(ox, oy, cov)` 写到 `(b.min.x - hi_left + ox, b.min.y - hi_top + oy)`，同格取 `max`。
6. 横向 `[1,2,1]/4` 滤波，逐行、边缘钳制（左右两端用自身重复）。外扩列本身不含墨迹，钳制等价于补零。纵向不滤波。
7. 每输出像素 `(x,y)`、通道 `c`：对 3 行取均值，列为 `x*3 + c`（相对 `hi_left`），结果 clamp 到 `[0,1]`。
8. transfer：`c' = 2c - c*c`，写 `(c'*255.0).round() as u8`。
9. `compose`：`out = bg_c + (fg_c - bg_c) * cov/255`，四舍五入；alpha 固定 255。输入 `u32` 按 `0xRRGGBB` 解包。

`lib.rs` 增加 `pub mod lcd;` 与 `pub use lcd::{LcdMask, compose, rasterize_mask};`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-term lcd --offline`
Expected: 6 个测试通过（或 fixture 缺失时打印 SKIP 并返回）。

- [x] **Step 5: 全量门禁与提交**

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
git add comtool-rs/crates/comtool-term/src/lcd.rs comtool-rs/crates/comtool-term/src/lib.rs
git commit -m "feat(rust): add 3x1 subpixel glyph masks"
```

---

### Task 2: `--selftest-lcd` 与 C# 参照图对比

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/selftest_lcd.rs`
- Create: `comtool-rs/crates/comtool-app/tests/fixtures/lcd-cjk-ref.png`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`、`comtool-rs/crates/comtool-app/src/main.rs`
- Test: `selftest_lcd.rs` 模块内 `#[cfg(test)]`

**Interfaces:**
- Consumes: Task 1 的 `rasterize_mask`、`compose`；`comtool_term::FontSet`。
- Produces:
  ```rust
  pub struct LcdReport { pub mae: f64, pub chroma_mae: f64, pub fringe_sign: f64 }
  pub fn render_probe(fonts: &comtool_term::FontSet) -> image::RgbaImage;
  pub fn compare(ref_img: &image::RgbaImage, out: &image::RgbaImage) -> LcdReport;
  pub fn run() -> i32;
  ```
- 探针常量：`BG: u32 = 0x1c1c1c`、`FG: u32 = 0xececec`、字符与列号同 C# 参照：`CJKALIGN` → 列 0..7，`abcABCxyz` → 列 12..20；CJK 与空格留空。
- 图像尺寸：宽 `ceil(21 * char_w)`，高 `ceil(char_h) + 4`（给下伸部和滤波留边），`ppp = 1.0`。
- 参照图以 `include_bytes!("../tests/fixtures/lcd-cjk-ref.png")` 编入，运行时解码。

- [x] **Step 1: 放入参照图**

```bash
cd /tmp/opencode/COMTool
mkdir -p comtool-rs/crates/comtool-app/tests/fixtures
cp /tmp/opencode/vm-rust-artifacts/r72-cjk.png comtool-rs/crates/comtool-app/tests/fixtures/lcd-cjk-ref.png
sha256sum comtool-rs/crates/comtool-app/tests/fixtures/lcd-cjk-ref.png
```
Expected: `b07684cebe867e5dcce2fc0ce0b9ad907d5439901538750005a498b2f753c617`。

- [x] **Step 2: 写失败的测试**

```rust
const REF: &[u8] = include_bytes!("../tests/fixtures/lcd-cjk-ref.png");

fn consolas_fonts() -> Option<comtool_term::FontSet> {
    comtool_term::FontSet::load_system_family_size("Consolas", 14.5).ok()
}

#[test]
fn probe_line_matches_csharp_reference() {
    let Some(fonts) = consolas_fonts() else { eprintln!("SKIP: 无 Consolas"); return; };
    let out = render_probe(&fonts);
    let r = image::load_from_memory(REF).unwrap().to_rgba8();
    let rep = compare(&r, &out);
    eprintln!("LCD MAE={:.2} chroma={:.2} sign={:.3}", rep.mae, rep.chroma_mae, rep.fringe_sign);
    assert!(rep.mae <= 18.0, "MAE {:.2} 应 <= 18", rep.mae);
    assert!(rep.fringe_sign >= 0.85, "彩边符号一致率 {:.3} 应 >= 0.85", rep.fringe_sign);
}

#[test]
fn identical_images_have_zero_error() {
    let Some(fonts) = consolas_fonts() else { eprintln!("SKIP: 无 Consolas"); return; };
    let out = render_probe(&fonts);
    let rep = compare(&out, &out);
    assert_eq!(rep.mae, 0.0);
    assert_eq!(rep.chroma_mae, 0.0);
}
```

`compare` 的判据与原型一致：只取 ASCII 单元格 0..7 与 12..20；每格在 ±2 px 内搜索最小全通道 MAE；同时统计 `|R-B|` 差值在色度上的平均误差，以及强彩边像素（参考图 `|R-B| > 40`）上 `(R-B)` 符号一致率。

- [x] **Step 3: 运行测试确认失败**

Run: `cargo test -p comtool-app selftest_lcd --offline`
Expected: 编译失败，`render_probe` / `compare` 未定义。

- [x] **Step 4: 实现 `selftest_lcd.rs` 与入口**

- `render_probe`：字体逐字取 `fonts.font_for(ch)`，CJK/空格跳过；笔位置 `x = col * char_w`，`y = baseline_px`（取自 `fonts.metrics(fonts.primary())`）；`phase = (x.fract(), y.fract())`；调用 Task 1 的掩码与合成，按 `floor(x) + mask.left`、`floor(y) + mask.top` 贴到 RGBA 画布（背景 `BG`）。
- `compare`：按上面判据实现；参考图与输出图都按 RGB 读取，越界视为背景。
- `run()`：优先 `FontSet::load_system_family_size("Consolas", 14.5)`，失败回落 `load_system_family_size("", 14.5)`；渲染并写 `COMTOOL_RS_LCD_OUT`（默认 `lcd-cjk.png`）；主字体名包含 `Consolas` 时与 `tests/fixtures/lcd-cjk-ref.png` 比较并打印报告，`mae > 18.0` 返回 2，否则 0；非 Consolas 打印“跳过数值门禁”并返回 0。
- `main.rs` 增加：
  ```rust
  if std::env::args().any(|a| a == "--selftest-lcd") {
      std::process::exit(comtool_app::selftest_lcd::run());
  }
  ```
- `lib.rs` 增加 `pub mod selftest_lcd;`。

- [x] **Step 5: 运行测试与自检命令**

Run: `cargo test -p comtool-app selftest_lcd --offline`
Expected: 2 个测试通过；Linux 上打印 SKIP，Windows 上 MAE ≤ 18。

Run: `cargo run -p comtool-app --offline -- --selftest-lcd`
Expected: 生成 `lcd-cjk.png`，打印字体几何与（Consolas 环境下）对比报告。

- [x] **Step 6: 全量门禁与提交**

```bash
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
git add comtool-rs/crates/comtool-app/src/selftest_lcd.rs \
        comtool-rs/crates/comtool-app/tests/fixtures/lcd-cjk-ref.png \
        comtool-rs/crates/comtool-app/src/lib.rs comtool-rs/crates/comtool-app/src/main.rs
git commit -m "test(rust): gate subpixel masks against the C# reference"
```

---

### Task 3: 位图缓存与图集 `comtool-app::glyph_atlas`

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/glyph_atlas.rs`
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`
- Test: `glyph_atlas.rs` 模块内 `#[cfg(test)]`

**Interfaces:**
- Consumes: Task 1 的 `LcdMask`、`rasterize_mask`、`compose`。
- Produces:
  ```rust
  pub const ATLAS_SIZE: usize = 2048;
  pub const FRAME_BUDGET: usize = 1024;

  #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
  pub struct GlyphKey { pub font_id: u64, pub ch: char, pub px_q: u16, pub phase: [u8; 2] }

  impl GlyphKey {
      pub fn new(font_id: u64, ch: char, size_px: f32, phase: (f32, f32)) -> Self;
  }

  #[derive(Clone, Copy, Debug, PartialEq)]
  pub struct AtlasEntry { pub uv: egui::Rect, pub size_px: [u16; 2], pub offset_px: [i32; 2] }

  pub struct GlyphAtlas { /* private */ }

  impl GlyphAtlas {
      pub fn new(ctx: &egui::Context) -> Self;
      pub fn begin_frame(&mut self, ppp: f32);
      pub fn entry(&mut self, key: GlyphKey, font: &ab_glyph::FontRef<'_>, fg: u32, bg: u32) -> Option<AtlasEntry>;
      pub fn texture_id(&self) -> egui::TextureId;
      /// 本帧因预算或分配失败返回过 None 时为真；`begin_frame` 清零。
      pub fn needs_repaint(&self) -> bool;
      pub fn reset(&mut self);
  }
  ```
- `GlyphKey::new` 量化：`px_q = (size_px.clamp(0.0, 1023.0) * 64.0).round() as u16`；`phase[i] = (phase[i].clamp(0.0, 0.999_9) * 4.0).floor() as u8`。
- `entry` 用相位桶中心 `(q as f32 + 0.5) / 4.0` 光栅，保证同键结果确定。
- 新增测试辅助（`#[cfg(test)]`）：`bitmap_count()`、`mask_count()`、`set_frame_budget(n)`、`force_used(n)`。

- [x] **Step 1: 写失败的测试**

```rust
fn test_context() -> egui::Context { egui::Context::default() }

fn fixture_font() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"),
        "/../../../avalonia/src/COMTool.App/Assets/Fonts/NotoSansMonoCJKsc-Regular.otf")).ok()
}

#[test]
fn key_quantizes_phase_and_size() {
    let key = GlyphKey::new(7, 'A', 14.5, (0.0, 0.24));
    assert_eq!(key.px_q, (14.5 * 64.0) as u16);
    assert_eq!(key.phase, [0, 0]);
    assert_eq!(GlyphKey::new(7, 'A', 14.5, (0.26, 0.99)).phase, [1, 3]);
    assert_eq!(GlyphKey::new(7, 'A', 14.5, (1.5, 0.0)).phase, [3, 0]);
}

#[test]
fn second_lookup_reuses_the_bitmap() {
    let Some(data) = fixture_font() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let ctx = test_context();
    let mut atlas = GlyphAtlas::new(&ctx);
    let key = GlyphKey::new(1, 'A', 14.5, (0.0, 0.0));
    let a = atlas.entry(key, &font, 0xececec, 0x1c1c1c).expect("应有位图");
    let b = atlas.entry(key, &font, 0xececec, 0x1c1c1c).expect("应命中缓存");
    assert_eq!(a.uv, b.uv);
    assert_eq!(atlas.bitmap_count(), 1);
}

#[test]
fn frame_budget_returns_none_then_recovers() {
    let Some(data) = fixture_font() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let ctx = test_context();
    let mut atlas = GlyphAtlas::new(&ctx);
    atlas.set_frame_budget(1);
    assert!(atlas.entry(GlyphKey::new(1, 'A', 14.5, (0.0, 0.0)), &font, 0xececec, 0x1c1c1c).is_some());
    assert!(atlas.entry(GlyphKey::new(1, 'B', 14.5, (0.0, 0.0)), &font, 0xececec, 0x1c1c1c).is_none());
    assert!(atlas.needs_repaint(), "预算用尽后应请求下一帧重绘");
    atlas.begin_frame(1.0);
    assert!(!atlas.needs_repaint(), "新一帧应清零重绘标志");
    assert!(atlas.entry(GlyphKey::new(1, 'B', 14.5, (0.0, 0.0)), &font, 0xececec, 0x1c1c1c).is_some());
}

#[test]
fn begin_frame_clears_a_full_atlas() {
    let Some(data) = fixture_font() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let ctx = test_context();
    let mut atlas = GlyphAtlas::new(&ctx);
    atlas.begin_frame(1.0); // 固定 ppp，避免下面因 ppp 变化走 reset()
    let key = GlyphKey::new(1, 'A', 14.5, (0.0, 0.0));
    assert!(atlas.entry(key, &font, 0xececec, 0x1c1c1c).is_some());
    atlas.force_used(ATLAS_SIZE * ATLAS_SIZE * 81 / 100);
    atlas.begin_frame(1.0);
    assert_eq!(atlas.bitmap_count(), 0, "超过 80% 应清空位图");
    assert_eq!(atlas.mask_count(), 1, "掩码应保留");
    assert!(atlas.entry(key, &font, 0xececec, 0x1c1c1c).is_some(), "清空后应能重新分配");
    assert_eq!(atlas.mask_count(), 1);
}

#[test]
fn reset_drops_masks_and_bitmaps() {
    let Some(data) = fixture_font() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let ctx = test_context();
    let mut atlas = GlyphAtlas::new(&ctx);
    atlas.entry(GlyphKey::new(1, 'A', 14.5, (0.0, 0.0)), &font, 0xececec, 0x1c1c1c);
    atlas.reset();
    assert_eq!(atlas.bitmap_count(), 0);
    assert_eq!(atlas.mask_count(), 0);
}

#[test]
fn missing_outline_is_negatively_cached() {
    let Some(data) = fixture_font() else { eprintln!("SKIP: fixture font"); return; };
    let font = ab_glyph::FontRef::try_from_slice(&data).unwrap();
    let ctx = test_context();
    let mut atlas = GlyphAtlas::new(&ctx);
    let key = GlyphKey::new(1, ' ', 14.5, (0.0, 0.0));
    assert!(atlas.entry(key, &font, 0xececec, 0x1c1c1c).is_none());
    assert!(atlas.entry(key, &font, 0xececec, 0x1c1c1c).is_none());
    assert_eq!(atlas.mask_count(), 1);
}
```

- [x] **Step 2: 运行测试确认失败**

Run: `cargo test -p comtool-app glyph_atlas --offline`
Expected: 编译失败，模块或类型未定义。

- [x] **Step 3: 实现图集**

- 图集纹理：`GlyphAtlas` 持有 `egui::Context` 克隆，`new` 时 `ctx.load_texture("comtool-term-lcd-atlas", ColorImage::new([ATLAS_SIZE, ATLAS_SIZE], vec![Color32::TRANSPARENT; ATLAS_SIZE*ATLAS_SIZE]), TextureOptions::NEAREST)`。
- 分配器：`next_x`、`next_y`、`row_h`；条目间 1 px；放不下时 `next_y += row_h + 1`，`next_x = 0`；整页放不下时置 `need_clear` 并返回 `None`（本帧不再新建）。
- `begin_frame(ppp)`：`budget_left = frame_budget`、`needs_repaint = false`；`ppp` 变化时 `reset()`（首次调用只记录 `ppp`，不重建纹理，否则首帧纹理 id 会变）；`need_clear` 或 `used >= 0.8 * ATLAS_SIZE²` 时清空像素（位图表、纹理、游标），保留掩码表与 `ppp`，并清 `need_clear`。
- `entry` 顺序：查位图表 → 命中返回；查掩码表（含 `None` 负缓存，存 `Option<Arc<LcdMask>>`，超过 4096 项清空）→ 预算/`need_clear` 检查 → `compose` → 分配 → `TextureHandle::set_partial(pos, image, TextureOptions::NEAREST)` → 记录并返回。
- `reset()`：清掩码表、位图表，重建纹理，清 `used`/游标/`ppp`。
- `pub fn needs_repaint(&self) -> bool`：本帧因预算或分配失败而返回过 `None` 时置真；`begin_frame` 清零。Task 4 用它请求重绘。
- `Cargo.toml` 给 `comtool-app` 加 `ab_glyph = { workspace = true }`（工作区已有依赖，不新增 crate）。
- `lib.rs` 增加 `pub mod glyph_atlas;`。

- [x] **Step 4: 运行测试确认通过**

Run: `cargo test -p comtool-app glyph_atlas --offline`
Expected: 6 个测试通过（fixture 缺失时 SKIP）。

- [x] **Step 5: 全量门禁与提交**

```bash
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
git add comtool-rs/crates/comtool-app/src/glyph_atlas.rs comtool-rs/crates/comtool-app/src/lib.rs
git commit -m "feat(rust): cache subpixel glyph bitmaps in an atlas"
```

---

### Task 4: 终端视口与 App 接线

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs`
- Modify: `comtool-rs/crates/comtool-app/src/app.rs:571-660`（`new` 字段）、`app.rs:921-923`（字体重载）、`app.rs:965-1065`（`draw_tab_terminal`）
- Test: `term_view.rs` 模块内 `#[cfg(test)]`

**Interfaces:**
- Consumes: Task 1 的 `compose`（经图集）、Task 3 的 `GlyphAtlas`/`GlyphKey`/`AtlasEntry`。
- Produces:
  ```rust
  pub fn draw_term(..., menu_actions: &mut Vec<crate::term_menu::Action>,
                   atlas: Option<&mut crate::glyph_atlas::GlyphAtlas>,
                   scroll: ScrollStyle);
  fn push_glyph_quad(mesh: &mut egui::Mesh, entry: &AtlasEntry, pen: egui::Pos2, ppp: f32);
  fn find_highlight_bg(row: u16, col: u16, rows: &[(u16, u16, u16, bool)],
                       hit: egui::Color32, current: egui::Color32) -> Option<u32>;
  ```
- `ComtoolApp` 新增字段：`glyph_atlas: Option<crate::glyph_atlas::GlyphAtlas>`、`lcd_enabled: bool`。

- [x] **Step 1: 写失败的单元测试**

```rust
#[test]
fn quad_lands_on_integer_device_pixels() {
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::User(0));
    let entry = crate::glyph_atlas::AtlasEntry {
        uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(0.5, 0.5)),
        size_px: [8, 12],
        offset_px: [-1, 3],
    };
    push_glyph_quad(&mut mesh, &entry, egui::pos2(10.4, 20.7), 1.0);
    let r = egui::Rect::from_min_max(egui::pos2(9.0, 23.0), egui::pos2(17.0, 35.0));
    for v in &mesh.vertices {
        assert!(r.expand(1e-4).contains(v.pos), "顶点 {:?} 应在 {r:?}", v.pos);
    }
    assert_eq!(mesh.vertices[0].uv, egui::pos2(0.0, 0.0));
}

#[test]
fn quad_maps_device_pixels_to_logical_points() {
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::User(0));
    let entry = crate::glyph_atlas::AtlasEntry {
        uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        size_px: [8, 12],
        offset_px: [-1, 3],
    };
    push_glyph_quad(&mut mesh, &entry, egui::pos2(10.4, 20.7), 1.25);
    let r = egui::Rect::from_min_max(egui::pos2(9.6, 22.4), egui::pos2(16.0, 32.0));
    for v in &mesh.vertices {
        assert!(r.expand(1e-4).contains(v.pos), "顶点 {:?} 应在 {r:?}", v.pos);
    }
}

#[test]
fn quad_keeps_overhanging_ink() {
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::User(0));
    let entry = crate::glyph_atlas::AtlasEntry {
        uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        size_px: [10, 12],
        offset_px: [-3, 0],
    };
    push_glyph_quad(&mut mesh, &entry, egui::pos2(10.0, 20.0), 1.0);
    let min_x = mesh.vertices.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
    let max_x = mesh.vertices.iter().map(|v| v.pos.x).fold(f32::NEG_INFINITY, f32::max);
    assert_eq!(min_x, 7.0, "负偏移不得被裁剪");
    assert_eq!(max_x, 17.0);
}

#[test]
fn find_highlight_bg_wins_over_cell_bg() {
    let rows = [(3u16, 4u16, 8u16, false), (5, 0, 2, true)];
    let hit = egui::Color32::from_rgb(0xff, 0xf3, 0xb0);
    let cur = egui::Color32::from_rgb(0xff, 0xb7, 0x4d);
    assert_eq!(find_highlight_bg(3, 5, &rows, hit, cur), Some(0xfff3b0));
    assert_eq!(find_highlight_bg(3, 9, &rows, hit, cur), None);
    assert_eq!(find_highlight_bg(5, 1, &rows, hit, cur), Some(0xffb74d));
    assert_eq!(find_highlight_bg(4, 1, &rows, hit, cur), None);
}

#[test]
fn lcd_off_emits_no_lcd_mesh() { /* 见 Step 2 */ }
```

测试模块的 `use super::{...}` 需加入 `find_highlight_bg, push_glyph_quad`。

- [x] **Step 2: 补绘制路径测试**

复用 `repeated_key_events_are_each_sent` 的构造代码，先 `tab.term.write(b"ABC")`，再把 `draw_term` 调用改为带 `atlas` 参数。新增两个测试：

```rust
#[test]
fn lcd_on_emits_a_textured_mesh() {
    // 构造同 repeated_key_events_are_each_sent，tab.term.write(b"ABC")，lcd = Some(&mut atlas)
    // 断言 output.shapes 中存在 Shape::Mesh(m)，且 m.texture_id == atlas.texture_id()
}

#[test]
fn lcd_off_emits_no_lcd_mesh() {
    // 同样输入，lcd = None
    // 断言没有任何 Shape::Mesh(m) 的 texture_id == atlas.texture_id()
}
```

`atlas.texture_id()` 在 `lcd = None` 的那次运行没有意义；先创建 atlas 取 id，关闭那次传入 `None`，然后只按“不存在该 id 的 Mesh”断言。

- [x] **Step 3: 运行测试确认失败**

Run: `cargo test -p comtool-app term_view --offline`
Expected: 编译失败，`push_glyph_quad` / `find_highlight_bg` 不存在或参数不匹配。

- [x] **Step 4: 实现 `push_glyph_quad` 与高亮背景**

```rust
fn push_glyph_quad(mesh: &mut egui::Mesh, entry: &AtlasEntry, pen: egui::Pos2, ppp: f32) {
    let x = (pen.x * ppp).floor() + entry.offset_px[0] as f32;
    let y = (pen.y * ppp).floor() + entry.offset_px[1] as f32;
    let rect = egui::Rect::from_min_size(
        egui::pos2(x / ppp, y / ppp),
        egui::vec2(entry.size_px[0] as f32 / ppp, entry.size_px[1] as f32 / ppp),
    );
    mesh.add_rect_with_uv(rect, entry.uv, egui::Color32::WHITE);
}
```

`find_highlight_bg`：对 `rows` 中 `row == row && col in start..end` 的条目返回 `current`/`hit` 打包成 `0xRRGGBB`；否则 `None`。

- [x] **Step 5: 替换字形绘制**

在 `draw_term` 第 5 步：

0. 文件顶部加 `use crate::glyph_atlas::{AtlasEntry, GlyphKey};`（`GlyphAtlas` 只在签名里用完整路径）。
1. 建 `font_map: Vec<(u64, &FontRef, egui::FontId)>`，代替现有的 `font_ids` 查找。
2. `let mut atlas = atlas;` `let ppp = ctx.pixels_per_point();` `if let Some(a) = atlas.as_deref_mut() { a.begin_frame(ppp); }` `let mut mesh = None;` `let mut fallback = Vec::new();` `let mut underlines = Vec::new();`
3. 每个字形：解析 `fg`（现有 `hl_cells` 覆盖逻辑不变）；`bg = find_highlight_bg(...).unwrap_or(g.bg)`；笔位置 `egui::pos2(ox + g.col*char_w, oy + g.row*char_h + baseline_px + g.dy)`。
4. 循环外 `let tex_id = atlas.as_deref().map(|a| a.texture_id());`。每个字形：
   ```rust
   let fx = pen.x - pen.x.floor();
   let fy = pen.y - pen.y.floor();
   let key = GlyphKey::new(g.font, g.ch, m.size_px * ppp, (fx, fy));
   match atlas.as_deref_mut().and_then(|a| a.entry(key, font_ref, fg, bg)) {
       Some(e) => {
           let m = mesh.get_or_insert_with(|| egui::Mesh::with_texture(tex_id.expect("启用的图集已有纹理")));
           push_glyph_quad(m, &e, pen, ppp);
       }
       None => fallback.push((g, fg)),
   }
   ```
5. `atlas` 为 `None` 时上面的 `and_then` 直接得到 `None`，所有字形都进 `fallback`。
6. 循环结束后：`if let Some(mesh) = mesh { painter.add(egui::Shape::mesh(mesh)); }`；逐条画 `fallback` 的 galley（沿用现有 `glyph_origin_y` 与 `galley_baseline` 计算）；再画收集的下划线（`uy` 公式不变）。
7. `atlas` 为 `Some` 且 `atlas.needs_repaint()` 时调用 `ctx.request_repaint()`。
8. 光标绘制不变，保持在最后。

- [x] **Step 6: App 接线**

- `new()`：`glyph_atlas: None`；`lcd_enabled: std::env::var("COMTOOL_RS_LCD").map(|v| v != "0").unwrap_or(true)`。
- `draw_tab_terminal`：在 `if let Some(tab) = self.tabs.get_mut(idx)` 之前：
  ```rust
  let atlas = if self.lcd_enabled {
      Some(self.glyph_atlas.get_or_insert_with(|| crate::glyph_atlas::GlyphAtlas::new(ctx)))
  } else { None };
  ```
  调用处传 `atlas`。
- `apply_terminal_font`：`self.fonts = fonts;` 之后 `if let Some(atlas) = &mut self.glyph_atlas { atlas.reset(); }`。

- [x] **Step 7: 运行测试确认通过**

Run: `cargo test -p comtool-app --offline`
Expected: 全部通过；关闭路径与开启路径各有一条 Mesh 断言通过。

- [x] **Step 8: 全量门禁与提交**

```bash
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
git add comtool-rs/crates/comtool-app/src/term_view.rs comtool-rs/crates/comtool-app/src/app.rs
git commit -m "feat(rust): render terminal glyphs with subpixel masks"
```

---

### Task 5: 验收记录

**Files:**
- Modify: `docs/superpowers/plans/2026-12-08-comtool-rust-term-cleartype.md`（勾选）
- Modify（保持未跟踪，不提交）：`docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md`

- [x] **Step 1: 本机数值自检**

Run: `cd comtool-rs && cargo run -p comtool-app --offline --release -- --selftest-lcd`
Expected: 写出 `lcd-cjk.png`，打印 `char_w`、`char_h`、`baseline`、`size`；有 Consolas 时打印 MAE ≤ 18、彩边符号一致率 ≥ 0.85。

- [x] **Step 2: VM 数值与图形验收**

在 VM（`172.16.66.163`，会话 2）运行同一命令，记录输出的数值与 PNG；再启动应用，用 `COMTOOL_RS_SHOT_DIR` 截图：

- 1000×700：33 行、行距 17 px、无裁切。
- 4× 放大：ASCII 左缘偏蓝、右缘偏红。
- 125%、150%：无错位、无灰度化。

VM 上只结束本次启动的 PID，不触碰用户进程。

- [x] **Step 3: 回填报告**

在未跟踪报告的对应小节记录：命令、字体几何、MAE/彩边数值、截图路径、缩放检查结论；没有实测的项写“待实测”，不写推断。

- [x] **Step 4: 提交计划勾选**

```bash
git add docs/superpowers/plans/2026-12-08-comtool-rust-term-cleartype.md
git commit -m "docs(rust): record the subpixel rendering acceptance"
```
