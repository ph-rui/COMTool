# Rust 终端子像素抗锯齿（ClearType）设计

- 状态：待评审
- 日期：2026-12-08
- 目标仓库：`https://github.com/ph-rui/COMTool`（`Neutree/COMTool` 的 fork）
- 当前基线：`0710b92`（`feature/rust-port`）
- 目标平台：Windows 10/11 为主，Linux、macOS 走同一代码路径
- 依赖约束：不新增 Rust 依赖，不改 `config.json`

## 1. 背景与目标

Rust 版终端当前与 C# 版存在最后一个可见差异：C# 使用 ClearType 次像素抗锯齿，字形边缘带方向固定的彩色镶边，笔画更实；Rust 版走 egui 的灰度抗锯齿，边缘只有明暗过渡，同字号下字重偏轻。

行高与基线已在 `2026-12-08-comtool-rust-term-line-metrics.md` 中改成与 C# 相同的 `FormattedText` 口径。本设计只处理字形抗锯齿，目标是在不引入新依赖、不改着色器的前提下，让终端网格的字形观感靠近 C#：

1. 边缘出现与 C# 同方向的彩边：左缘偏蓝，右缘偏红。
2. ASCII 字形与 C# 参照图的逐格平均绝对误差不高于灰度路径，且不高于 18（原型实测 17.05）。
3. 字形墨量与 C# 对齐，不因彩边处理而变粗或变细。
4. 侧栏、按钮、对话框等非终端文本继续使用 egui 灰度抗锯齿，不受影响。

## 2. 原型取证

动手前用可丢弃原型验证了掩码来源与合成公式，原型位于 `/tmp/opencode/lcd-proto`，未进入仓库。输入与基准：

- 参照图：C# 原生 1× 截图 `r72-cjk.png`，549×383，首行 `CJKALIGN校验abcABCxyz 测试`；Consolas 14.5 px，字格 7.972 px，基线 12.008 px；前景 `#ececec`，背景 `#1c1c1c`；SHA-256 `b07684cebe867e5dcce2fc0ce0b9ad907d5439901538750005a498b2f753c617`。
- 比较范围：只取 ASCII 字格 0..7（`CJKALIGN`）与 12..20（`abcABCxyz`），避开 CJK 字形的 hinting 干扰。
- 对齐方式：每格在 ±2 px 内取最优整数平移后计算 MAE。

| 方案 | 全通道 MAE | 亮度 MAE | 色度 MAE | 墨量 | 实心像素 | 彩边均值 |
|---|---|---|---|---|---|---|
| C# 参照 | — | — | — | 490.6 | 130 | 113.3 |
| 当前灰度 + `2c−c²` | 19.12 | 16.91 | 26.27 | 489.0 | 290 | 0 |
| 3× 超采样 + `2c−c²` | 18.01 | 17.08 | 24.25 | 454.0 | 201 | 116.3 |
| 3× 超采样 + 1-2-1 + `2c−c²` | 17.05 | 16.20 | 21.09 | 485.9 | 163 | 96.9 |

结论：

- 自算掩码能复现 ClearType 的彩边。强彩边像素上与 C# 的 R−B 相关为 0.749，符号一致率 87.1%，方向正确。
- 墨量与 C# 基本一致（485.9 对 490.6）；色度误差由 26.27 降到 21.09。
- 剩余差距来自 hinting。C# 由 DirectWrite 做 full hinting，竖笔吸附到整像素；`ab_glyph` 不做 hinting，竖笔摊在 2 px 上，实心像素 163 对 130。这一项换 transfer 曲线无法消除。
- C# 截图的 sRGB 值逐通道等于 `bg + (fg − bg) · cov`，按通道混合的模型成立。

## 3. 目标与非目标

### 3.1 目标

- 终端网格内的单色字形改用 3×1 子像素掩码渲染。
- 掩码与合成完全在 CPU 侧完成，GPU 只画带纹理的四边形。
- 保留现有底色、查找高亮、下划线、光标、滚动条的绘制顺序与几何。
- 提供关闭开关，可退回当前灰度路径做 A/B。
- 掩码生成函数与绘制层解耦，后续可替换为 DirectWrite 掩码而不改绘制管线。

### 3.2 非目标

- 不做 DirectWrite `DWRITE_TEXTURE_CLEARTYPE_3x1` 掩码接入。该路径只在 Windows 可用，且需要新增 `windows` 依赖，留待后续评估。
- 不改 egui 的全局字体渲染，不自定义 GL 着色器，不 fork epaint。
- 不处理彩色 emoji 和位图字体。此类字形继续走现有 `painter.galley`。
- 不为浅色主题单独标定 transfer；当前只在暗色终端底色上校准。
- 不在 125%/150% 缩放下做像素级验收，只做快速检查。

## 4. 成功标准

1. ASCII 逐格对比：与 `r72-cjk.png` 的平均 MAE 不高于 18（灰度路径 19.12，原型 17.05）。
2. 彩边方向：左缘 B > R、右缘 R > B；与 C# 的 R−B 符号一致率不低于 85%。
3. 稳定画面下每帧新增位图为 0；持续输出时无逐帧整表重建。
4. 关闭开关后输出与当前构建逐像素一致。
5. VM 1000×700 截图：33 行、行距 17 px、4× 放大可见彩边、无裁切。
6. `cargo test --workspace` 全绿；`cargo clippy --workspace --all-targets -- -D warnings` 无告警。

## 5. 总体方案

采用字形级预合成位图加图集：

1. `comtool-term` 生成 3×1 覆盖率掩码，按前景/背景合成不透明 RGBA 位图。
2. `comtool-app` 用一张 RGBA 图集缓存位图，位图键包含字体、字形、物理字号、亚像素相位、前景、背景。
3. `term_view` 对每个字形查表，得到一个落在整数物理像素上的四边形，追加进同一张 `Mesh` 一次提交。
4. 图集容量不足或单帧新增过多时，逐字回退到现有 `painter.galley`。

不选自定义着色器：纹理只存覆盖率、颜色走顶点属性的方案缓存更省，但要把 `egui_glow` 提为直接依赖并自行管理 GL 状态，代价大于收益。终端的前景/背景组合受 ANSI 调色板和主题限制，按颜色缓存位图的命中率足够；真彩色输出若造成频繁重建，再评估着色器方案。

不选整幅 CPU 画布：改动面最大，滚动时要整屏上传，且会重写当前底色与高亮的绘制顺序。

## 6. 组件设计

### 6.1 掩码与合成：`comtool-rs/crates/comtool-term/src/lcd.rs`

```rust
pub struct LcdMask {
    /// 相对笔位置的整数像素偏移（可为负）。
    pub left: i32,
    pub top: i32,
    pub width: u16,
    pub height: u16,
    /// 每像素 3 字节：R/G/B 覆盖率 0..=255。
    pub cov: Vec<u8>,
}

/// 在 3× 尺度上光栅，3×3 分块降采样，R/G/B 取左/中/右列。
/// phase 为字形笔位置相对整数设备像素的小数部分，取值 [0,1)。
pub fn rasterize_mask(
    font: &ab_glyph::FontRef<'_>,
    glyph: ab_glyph::GlyphId,
    px_size: f32,
    phase: (f32, f32),
) -> Option<LcdMask>;

/// 逐通道合成不透明 RGBA8：out = bg + (fg - bg) * cov。
pub fn compose(mask: &LcdMask, fg: [u8; 3], bg: [u8; 3]) -> Vec<u8>;
```

生成步骤：

1. 以 `px_size * 3` 光栅字形到覆盖整个 ink 范围的 3× 缓冲，笔位置加上 `phase * 3`。缓冲原点取输出像素网格的整数倍（3 的倍数），保证后续 3×3 分块的列与屏幕像素列一一对应。
2. 在 3N 宽的高分辨率缓冲上做 `[1,2,1]/4` 横向滤波。滤波只作用于水平方向，纵向保持原采样。
3. 每个 3×3 块分别对三列取均值，得到该像素的 R/G/B 覆盖率。
4. 每通道套 `c' = 2c − c²`。epaint 的暗色默认 transfer（`TwoCoverageMinusCoverageSq`）是同形曲线；原型直接对覆盖率套用后与 C# 的 sRGB 值最接近。

`compose` 直接在同一函数内完成 `u8` 取整，输出 alpha 固定 255。终端底色不透明，因此不存在预乘问题。

`Option` 返回 `None` 表示该字形没有轮廓（彩色 emoji、位图字体、缺字），调用方回退。

### 6.2 缓存与图集：`comtool-rs/crates/comtool-app/src/glyph_atlas.rs`

```rust
pub struct GlyphKey {
    pub font_id: u64,
    pub glyph: char,
    pub px_size_q: u16, // 物理字号，1/64 px 量化
    pub phase_x: u8,    // 0..=3
    pub phase_y: u8,    // 0..=3
}

pub struct AtlasEntry {
    pub uv: egui::Rect,
    pub size_px: [u16; 2],
    pub offset_px: [i16; 2], // 位图左上角相对笔位置
}

pub struct GlyphAtlas { /* 纹理、shelf 分配器、掩码缓存、位图缓存 */ }

impl GlyphAtlas {
    pub fn new(ctx: &egui::Context) -> Self;
    /// 确保位图存在；本帧新增超出预算或分配失败时返回 None。
    pub fn entry(
        &mut self,
        key: GlyphKey,
        font: &ab_glyph::FontRef<'_>,
        fg: u32,
        bg: u32,
    ) -> Option<AtlasEntry>;
    pub fn texture_id(&self) -> egui::TextureId;
    /// 主字体、字号或 ppp 变化时清空全部缓存。
    pub fn reset(&mut self);
}
```

- `GlyphAtlas` 持有 `egui::Context` 的克隆（epaint 内部为 `Arc`），只在重建纹理时使用。

- 掩码缓存以 `GlyphKey` 为键，与颜色无关。位图缓存以 `(GlyphKey, fg, bg)` 为键。
- 相位按 1/4 px 量化，每轴 4 档，共 16 种，最大位置误差 0.125 px。再细分只增加缓存，肉眼不可辨。
- 图集 2048×2048 RGBA8，shelf 分配，条目之间留 1 px 间隔，纹理选项 `TextureOptions::NEAREST`。
- 新增位图用 `TextureHandle::set_partial` 上传，只写目标矩形。

### 6.3 绘制改动：`comtool-rs/crates/comtool-app/src/term_view.rs`

替换现有第 5 步的逐格 `layout_no_wrap` + `painter.galley`：

1. 由 `m.char_w`、`m.char_h`、`m.baseline_px`、`g.dy` 算出笔位置（逻辑点）。
2. 乘 `ppp` 得到设备位置，取 `floor` 得整数像素原点，小数部分作为相位。
3. 用 `GlyphKey` 与有效前景/背景取 `AtlasEntry`。
4. 四边形最小角落在 `(整数设备原点 + 位图偏移) / ppp`，尺寸为 `位图尺寸 / ppp`，`uv` 取条目值。
5. 全部四边形写进一张 `egui::Mesh`，`texture_id` 为图集纹理，顶点色为白色，最后 `painter.add(egui::Shape::mesh(mesh))`。

保持不变的部分：

- 底色、同色 fill、查找高亮矩形、滚动条。
- 下划线仍按现有逻辑在字形之后单独画线。
- 光标仍是 1 px 描边，画在字形之后。
- 查找命中的前景覆盖逻辑不变：只改前景色，合成时把高亮色作为该字形的背景。

有效背景按字形取：普通单元格取 `g.bg`；高亮行上的字形取该行的高亮矩形色。位图是不透明的，背景若取错，字形周围会出现一块与底色不符的矩形。因此 `bg` 参与位图键。

### 6.4 接线：`comtool-rs/crates/comtool-app/src/app.rs`

- `App` 新增 `glyph_atlas: GlyphAtlas`，跨标签页共用，在首帧构造。
- `draw_term` 增加 `atlas: &mut GlyphAtlas` 参数。
- `COMTOOL_RS_LCD=0` 时走现有 galley 路径，两条路径共用同一套几何计算。
- `ppp` 变化、终端字号变化、字体族变化时调用 `reset()`。`App` 已有这些状态变化的入口，在对应位置加一行。

## 7. 对齐与相位

行高 16.978 px、字格 7.972 px 都是非整数，行顶与笔位置的小数部分每行、每列都不同。处理方式：

- 四边形必须落在整数物理像素上。`NEAREST` 采样在非整数落点会重复或丢掉某一列，三个通道随之错位；线性过滤则直接把彩边混成灰度。
- 小数部分不四舍五入掉，而是作为相位传给掩码生成，由掩码体现半像素位置。
- 纵向相位同样参与：基线 `row_top + baseline_px + dy` 乘 `ppp` 后取小数部分。行距非整数时，各行的纵向相位不同，缓存键因此包含 `phase_y`。
- 基线不再经过 galley 基线取整。`glyph_origin_y` 仅保留给回退路径。

## 8. 容量、失效与回退

- 图集占用超过 80% 时，在下一帧新建纹理、清空位图缓存，掩码缓存保留。新建纹理只在跨过阈值的那一帧发生。
- 单帧新增位图超过 1024 个时，超出部分本帧回退到 `painter.galley`，下一帧继续建。避免一次输出整屏新字形时集中光栅造成卡顿。
- 掩码缓存约 1 MB 量级；字体、字号、`ppp` 变化时与位图缓存一起清空。
- `rasterize_mask` 返回 `None` 时逐字回退。回退字形仍按现有共享基线逻辑落字。
- 主题只改颜色时不清空掩码，只让新颜色生成新的位图键。旧位图随图集整体清空回收。

## 9. 边界与错误处理

- 位图 ink 范围可以超出单元格。四边形不做逐格裁剪，只依赖面板裁剪矩形，避免 `W`、`l` 等贴边字形被切。相邻单元格的墨迹重叠时按行优先顺序绘制，与当前 galley 的叠放顺序一致。
- 空格、宽字符占位格不产生字形，沿用 `build_frame` 的现有判断。
- `ppp` 为非整数（125%、150%）时相位照常计算，不额外取整。
- 位图宽度或高度为 0 时不入图集，直接跳过该字形。
- 图集分配失败时不 panic，回退 galley，并在下一帧尝试清空重建一次。

## 10. 平台差异

- 掩码生成只用 `ab_glyph`，Windows、Linux、macOS 行为一致。
- `NEAREST` 在三个平台上都不做通道插值，彩边不会被过滤掉；不依赖任何 GL 扩展。
- 子像素排列固定为 R-G-B 横向。若后续要为 BGR 面板提供开关，只在 `compose` 里交换首尾通道。

## 11. 测试计划

单元测试（`comtool-term`）：

- 掩码通道顺序：一个竖笔字形，左缘像素 B 通道覆盖率高于 R，右缘相反。
- 相位稳定性：同一字形在 `phase_x = 0` 与 `0.5` 下，墨量差异在 1% 以内，重心水平偏移与相位差同向。
- 合成端点：`cov = 0` 输出背景色，`cov = 255` 输出前景色，中间值落在两者之间。
- 无轮廓字形返回 `None`。

单元测试（`comtool-app`）：

- 缓存命中：相同键第二次调用不新增位图。
- 图集 80% 触发清空后，旧 `uv` 不再被复用，新键重新分配。
- 单帧预算超出时返回 `None`，下一帧恢复。
- 关闭开关时 `draw_term` 的绘制指令与当前构建一致（可用形状计数或快照对比）。

新增 `--selftest-lcd`：

- 用与产品相同的 `rasterize_mask` 与 `compose` 在 CPU 侧渲染参照行，写 `lcd-cjk.png`。
- 给定 `r72-cjk.png` 时输出 ASCII 逐格最优对齐后的 MAE、色度误差与彩边符号一致率。
- 该命令不开窗口，可在 VM 会话 2 直接运行。

人工验收：

- VM 1000×700 截图，4× 放大查看彩边；与 C# 并排对照。
- 用户 1920×1039 窗口并排截图。
- 125%、150% 缩放各截一张，确认无错位、无灰度化。

回归：

- `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`。
- 连续输出 400 行，与当前构建对比 CPU 占用与帧耗时，差值记入报告；VM 噪声大，不设硬门槛。

## 12. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| 真彩色文本导致位图缓存膨胀 | 图集频繁整体重建，出现卡顿 | 图集 80% 清空、单帧 1024 上限、逐字回退；实测命中率不足时改用着色器方案 |
| 1/4 px 相位量化可见抖动 | 文字横向轻微跳动 | 相位随位置连续变化，量化误差 0.125 px；若可见，提高到 1/8 px（缓存翻倍） |
| `2c−c²` 在浅色主题上偏黑 | 浅色主题字形变粗 | 只在暗色终端上启用本路径；浅色主题回退灰度，后续另标定 |
| 非整数 `ppp` 下四边形落点误差 | 彩边错位、字距不均 | 四角落点由整数设备像素反算逻辑坐标，尺寸同样按设备像素换算 |
| hinting 差距仍在 | 与 C# 笔画锐度不同 | 本设计不承诺像素级一致；掩码函数独立，后续可换 DirectWrite 掩码 |

## 13. 实施顺序

1. `lcd.rs`：掩码生成与合成，含单元测试；不改绘制层。
2. `--selftest-lcd`：CPU 渲染参照行，先在本机与 VM 上拿到 MAE 与彩边数据。
3. `glyph_atlas.rs`：缓存、图集、预算与清空逻辑，含单元测试。
4. `term_view.rs` 与 `app.rs` 接线，默认开启，`COMTOOL_RS_LCD=0` 可关。
5. VM 截图对照与缩放检查，回填报告。
6. 全量回归后提交。

## 14. 明确不做

- 不接入 DirectWrite 掩码，不改 `Cargo.toml` 的平台依赖。
- 不改 egui、epaint、egui_glow 的源码或版本。
- 不把终端改成整屏纹理。
- 不为侧栏、按钮、对话框启用子像素抗锯齿。
- 不做 BGR 面板的配置项。
- 不调整行高、基线、字宽，这些已在上一任务固定并有单测。
