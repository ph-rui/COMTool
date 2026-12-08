# 终端行高与基线对齐 C# 度量

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax.

**Goal:** 把 Rust 终端的行高与基线改成与 C# `FormattedText` 相同的值，消除同尺寸下 14 % 更密的行距。

**Architecture:** 行高统一由 `comtool_term::fontmap` 的 `FontMetrics` 给出（ascent + descent + lineGap），基线为 ascent + lineGap/2（半行距）；绘制层只消费这两个字段，字形光栅尺寸仍取字号。改动只影响行位置，不改字形。

**Tech Stack:** Rust 2021、egui/eframe 0.37、ttf-parser、alacritty_terminal（经 `comtool-term` 封装）。

**Spec:** 本文件第 1 节；C# 侧基准见 `avalonia/third_party/iciclecreek/src-4.1.8/Iciclecreek.Terminal/TerminalView.cs` 的 `UpdateTextMetrics()`（`_charHeight = FormattedText.Height`、`_baseline = FormattedText.Baseline`）。

## 1. 取证与基准

用户并排截图（1920×1039，终端字号 14.5 px）：

| 指标 | Rust | C# |
|---|---|---|
| '0' 前进宽度 | 7.972 px | 7.972 px |
| 行高 | 14.500 px | 16.978 px |
| 行顶到基线 | 10.769 px | 12.0 px |
| 同高文本区可见行数 | 61 | 52 |

- VM 自检 `vm-rust-selftest.log`：`char_w=7.972 char_h=14.500 baseline=10.769 size=14.5`。
- C# 自检 `cs-r72.log`：`charW=7.972 charH=16.978`，英文基线落在行内第 11 行。
- `consola.ttf` 实测（`fontTools`）：upm 2048，hhea ascent 1521、descent −527、lineGap 350。
  14.5 px 下行高 2398/2048×14.5 = **16.978**，lineGap = **2.478**，基线 = 10.769 + 2.478/2
  = **12.008**。当前 `compute_metrics` 漏掉 lineGap，基线也少了半个 lineGap。
- 两版字形宽度一致，说明字号与字体相同，差异只在行度量。

## 2. 全局约束

1. 不新增 Rust 依赖；`config.json` 与 C# 双向兼容。
2. 每个任务结束：`cargo test --workspace` 全绿、`cargo clippy --workspace --all-targets -- -D warnings` 无告警；本地 cargo 需 `export PATH="$HOME/.cargo/bin:$PATH"` 并加 `--offline`。
3. 提交前缀仅 `feat|fix|test|docs(rust)`；不运行 `cargo fmt --all`。
4. 报告 `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md` 保持未跟踪、不提交。
5. VM 上不得终止用户正在运行的进程。

## 3. Review Focus

- 绘制层的 `FontId` 若继续用 `char_h`，行高变大后字形会被同步放大 17 %；必须改用 `size_px`。
- lineGap 为 0 或负值的字体不得产生非正行高或越界基线（`line_height.max(1.0)`、基线钳在 `[0, 行高]`）。
- CJK 居中公式同时依赖 `cell_h/2` 与基线，两者各变 1.239 px，`dy` 必须保持不变。
- 滚动、选区、命中测试与可见行数除法的除数从 14.5 变为 16.978，不能再有硬编码 14.5 的几何。
- CPU 光栅（`rasterize`）与自检的 `measure_rows` 按行高切行，行高变化后 CJK 顶/底差应落在 C# 的 ±1 px 内。

---

### Task 1: 行度量含 lineGap

**Files:**
- Modify: `comtool-rs/crates/comtool-term/src/fontmap.rs:40-78`（`FontMetrics`、`compute_metrics`）
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs:19-27`（`raster_metrics`）、`:412-420`（`FontId`）、`:1-10`（模块注释）
- Modify: `comtool-rs/crates/comtool-app/src/smoke.rs:34-42`、`comtool-rs/crates/comtool-app/src/selftest_raw4.rs:36-44`、`comtool-rs/crates/comtool-term/tests/replay_pixel.rs:36-44`（`baseline_px` 取值）

**Interfaces:**
- Produces: `FontMetrics::baseline_px: f32`（行顶到基线）、`FontMetrics::line_height_px: f32`（含 lineGap）。
- Produces: `fn line_metrics(size_px: f32, ascent_px: f32, descent_px: f32, line_gap_px: f32) -> (f32, f32)`，返回 `(line_height_px, baseline_px)`。

- [x] **Step 1: 写失败测试**

`fontmap.rs` 测试模块新增：

```rust
#[test]
fn consolas_metrics_match_csharp_formatted_text() {
    // consola.ttf：upm 2048，hhea 1521/−527/350，字号 14.5。
    // C# `FormattedText` 实测 charH=16.978（cs-r72.log），基线与行内第 11 行为底一致。
    let (line_h, baseline) = line_metrics(14.5, 10.7688, 3.7312, 2.4780);
    assert!((line_h - 16.978).abs() < 0.01, "line_h={line_h}");
    assert!((baseline - 12.008).abs() < 0.01, "baseline={baseline}");
}
```

- [x] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-term consolas_metrics_match_csharp_formatted_text`
Expected: 编译失败（`line_metrics` 未定义）。

- [x] **Step 3: 实现**

`fontmap.rs` 新增结构字段与纯函数：

```rust
pub struct FontMetrics {
    pub size_px: f32,
    pub ascent_px: f32,
    pub descent_px: f32,
    /// 行顶到基线的距离：ascent + lineGap/2（C# `FormattedText.Baseline`）。
    pub baseline_px: f32,
    /// 行高：ascent + descent + lineGap（C# `FormattedText.Height`）。
    pub line_height_px: f32,
    pub char_width_px: f32,
}

fn line_metrics(size_px: f32, ascent_px: f32, descent_px: f32, line_gap_px: f32) -> (f32, f32) {
    let line_height = (ascent_px + descent_px + line_gap_px).max(1.0);
    let baseline = (ascent_px + line_gap_px * 0.5).clamp(0.0, line_height);
    (line_height, baseline)
}
```

`compute_metrics` 读取 `face.line_gap()` 并调用该函数；把 `baseline_px` 写入返回值。

三个调用点的 `baseline_px` 由 `m.ascent_px` / `fm.ascent_px` 改为对应的 `baseline_px`；
`term_view.rs` 的 `FontId::new(m.char_h, …)` 改为 `FontId::new(m.size_px, …)`，模块注释同步改为
“行高 = ascent+descent+lineGap，字形按 size_px 落字”。

- [x] **Step 4: 全量检查**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --workspace --offline && cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: 全部通过，无告警。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates
git commit -m "fix(rust): include the line gap in terminal row metrics"
```

### Task 2: VM 实测与文档

**Files:**
- Modify: `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md`（未跟踪，不提交；§6 与 §7 第 3 条）
- Modify: `docs/superpowers/plans/2026-12-08-comtool-rust-term-line-metrics.md`（本文件「结果」）

- [x] **Step 1: 构建并部署**

Run: `python3 /tmp/opencode/build_perf.py`
Expected: `build rc=0`，`perf-app.exe` 部署成功。

- [x] **Step 2: 自检对照**

在 VM 会话 2 运行 `perf-app.exe --selftest-replay-raw4` 与 `--selftest-smoke`，取回日志。
Expected: `char_h=16.978 baseline=12.008`；`raw4` 的 CJK 顶/底差与 C# `cs-r72.log` 的
`1..14` / `2..11` 相差不超过 1 px。

- [x] **Step 3: 截图对照**

用与并行截图相同的字号 14.5 运行，截终端区域，测量行距（应为 16.978 px）与可见行数
（同高窗口 52 行），确认无裁切、无重叠。

- [x] **Step 4: 提交文档**

```bash
git add docs/superpowers/plans/2026-12-08-comtool-rust-term-line-metrics.md
git commit -m "docs(rust): record terminal line metric parity with C#"
```

## 4. 结果

- 提交 `bca2c2a`：`FontMetrics` 增加 `baseline_px`，行高改为 ascent + descent + lineGap，
  基线为 ascent + lineGap/2；`raster_metrics` 与三个自检调用点改用新基线，绘制层
  `FontId` 改用 `size_px`。本机 53 个目标、682 项通过，`clippy -D warnings` 无告警。
- VM release 36,402,176 B。`--selftest-smoke` 与 `--selftest-replay-raw4` 输出
  `char_w=7.972 char_h=16.978 baseline=12.008 size=14.5`；raw4 混排行 CJK 顶差 −1、
  底差 +3，与 C# `--selftest-r72` 的 −1/+3 相同。
- GUI 截图 `shots-metric1/shot-0021.png`（1000×700）：可见 33 行、行距 17 px；
  同内容行（0380、0399）的墨迹范围与像素数与修复前一致，字形未放大。
- 灰度抗锯齿管线未改动：与 C# ClearType 的锐度差异仍在，已记入报告 §6/§7。
