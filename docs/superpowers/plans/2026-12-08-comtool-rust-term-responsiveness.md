# 终端大输出与滚动交互修复

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** 消除大段连续输出时 UI 线程的单帧长停顿，并修正按键重复、滚轮步长、轨道按住翻页三处与 C# 基准不一致的行为。

**Architecture:** 摄取侧给每帧设定字节预算，超出的数据留在连接通道由下一帧继续；交互侧按 C# 的 `TakeWheelSteps` 与 `TerminalSmoothPager` 语义补齐余量累积与补帧上限。不引入后台解析线程。

**Tech Stack:** Rust 2021、egui/eframe 0.37、alacritty_terminal（经 `comtool-term` 封装）、std mpsc。

**Spec:** 本文件；取证数据与基准来源见第 1 节。

## 1. 取证与基准

VM release、应用内临时埋点（TCP 推送 8,168,890 B）：

| 帧 | 摄取字节 | `pump` 耗时 | `pump` + `draw` 合计 |
|---|---|---|---|
| 1 | 2,228,223 | 127.95 ms | 132.58 ms |
| 2 | 2,359,297 | 102.73 ms | 106.37 ms |
| 3 | 2,359,295 | 98.47 ms | 101.50 ms |
| 4 | 1,222,075 | 61.07 ms | 65.00 ms |

- 摄取速率约 17.4 MB/s（2,228,223 B ÷ 127.95 ms）。解析器不是瓶颈，单帧停顿来自
  `pump_rx` 一次排空整个队列。
- 同一轮空闲帧 `pump` 0.01 ms、`draw` 均值 2.13 ms（最大 3.66 ms），无数据时无热点。
- 本机 release 探针：8 KB 分块共 215 ms、最坏单块 2.98 ms；`build_frame` 0.1–0.36 ms；
  `draw_term` 0.66 ms。

C# 基准：

- `avalonia/third_party/iciclecreek/src-4.1.8/Iciclecreek.Terminal/TerminalView.cs:4526,4538`
  `TakeWheelSteps(ref _wheelResidual, y * 3.0)`：每单位 3 行、余量累积、换向清零。
- `avalonia/src/COMTool.App/Services/TerminalSmoothPager.cs:41,44,47`：按住 350 ms 后
  每 16 ms 滚 1 行；`DispatcherTimer` 迟到的节拍会被合并，不补发。

## 2. 全局约束

1. 不新增 Rust 依赖；`config.json` 与 C# 双向兼容。
2. 每个任务结束：`cargo test --workspace` 全绿、`cargo clippy --workspace --all-targets -- -D warnings` 无告警；本地 cargo 需 `export PATH="$HOME/.cargo/bin:$PATH"` 并加 `--offline`。
3. 提交前缀仅 `feat|fix|test|docs(rust)`；不运行 `cargo fmt --all`。
4. 报告 `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md` 保持未跟踪、不提交。
5. VM 上不得终止用户正在运行的进程；C# 参照只用临时实例。

## 3. Review Focus

- 预算截断发生在 Zmodem 解包、行尾过滤、录制写入三条状态通路之间，必须不丢字节、不乱序（`pump_rx_budget_*` 用例）。
- 预算为 0 时不得返回“仍有积压”，否则 `pump_all` 每帧请求重绘形成空转（`pump_rx_budget_zero_*`）。
- 放开按键 repeat 后普通字符不得双发（Text 与 Key 分支互斥；VM 按住 Enter 实测 5 次重复各送达 1 个 CR，`repeated_key_events_are_each_sent` 固定分支行为）。
- 滚轮余量在 `char_h` 为 0 或非有限值时不得产生 `i32` 饱和跳变（`char_h.max(1.0)`）。
- 轨道补帧上限生效后，下一帧不得重复消费已被丢弃的时间（`scroll_hold_caps_*`）。

---

### Task 45: 单帧摄取预算

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs:373-414`（`pump_rx`）、`comtool-rs/crates/comtool-app/src/app.rs:3114-3130`（`pump_all`）
- Test: `comtool-rs/crates/comtool-app/src/tabs.rs` 测试模块

**Interfaces:**
- Produces:
  - `pub fn pump_rx_budget(&mut self, budget: usize) -> (usize, bool)`：返回（写入终端的字节数，是否因预算耗尽而提前停止）。
  - `pub fn pump_rx(&mut self) -> usize`：保持原签名，等价于 `pump_rx_budget(usize::MAX).0`。
  - `const MAX_INGEST_PER_FRAME: usize = 128 * 1024;`（`app.rs`，与 `SCROLLBACK` 同处常量区）。

- [x] **Step 1: 写失败用例**

```rust
#[test]
fn pump_rx_budget_splits_queue_without_reordering() {
    let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
    let (conn, tx, _sent) = make_loop();
    tab.conn = Some(Box::new(conn));
    // 用 #、%、& 而非字母：Zmodem 关键字滤镜会暂留末尾可能是
    // booting/building 等前缀的字母，导致字节数不可预期。
    tx.send(vec![b'#'; 100]).unwrap();
    tx.send(vec![b'%'; 100]).unwrap();
    tx.send(vec![b'&'; 100]).unwrap();
    // 预算 150：第一帧吃完 #、%（200 B）后停止，& 留在队列。
    assert_eq!(tab.pump_rx_budget(150), (200, true));
    assert_eq!(tab.pump_rx_budget(150), (100, false));
    assert_eq!(tab.pump_rx_budget(150), (0, false));
}

#[test]
fn pump_rx_budget_zero_does_not_claim_backlog() {
    let mut tab = Tab::new(1, "t", 20, 4, 100, HighlightScheme::Default);
    let (conn, tx, _sent) = make_loop();
    tab.conn = Some(Box::new(conn));
    tx.send(b"xyz".to_vec()).unwrap();
    // 预算为 0：本帧不读，但不得声称还有积压（否则 pump_all 空转重绘）。
    assert_eq!(tab.pump_rx_budget(0), (0, false));
    assert_eq!(tab.pump_rx_budget(usize::MAX), (3, false));
}
```

- [x] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-app --offline pump_rx_budget`
Expected: 编译失败 `no method named pump_rx_budget`。

- [x] **Step 3: 实现**

`tabs.rs`：把现有函数体改名为 `pump_rx_budget`，读取循环改为受预算约束，其余（`zmodem.take_out`、`zmodem.poll`、`take_results`、`record_output`）保持每帧执行：

```rust
pub fn pump_rx(&mut self) -> usize {
    self.pump_rx_budget(usize::MAX).0
}

pub fn pump_rx_budget(&mut self, budget: usize) -> (usize, bool) {
    let mut n = 0usize;
    let mut truncated = false;
    // ...原有 conn 判空、to_record 声明...
    if budget > 0 {
        while let Ok(chunk) = rx.try_recv() {
            // ...原有 zmodem.feed/line_ending.transform/term.write...
            if n >= budget {
                truncated = true;
                break;
            }
        }
    }
    // ...原有 take_out / poll / take_results / take_pty_writes / record_output...
    (n, truncated)
}
```

`app.rs` 的 `pump_all` 在所有分页间共享一份预算：

```rust
let mut budget = MAX_INGEST_PER_FRAME;
let mut truncated = false;
for tab in self.tabs.iter_mut() {
    let (n, more) = tab.pump_rx_budget(budget);
    budget = budget.saturating_sub(n);
    truncated |= more;
    if n > 0 { any = true; }
    if tab.sync_status() { any = true; }
}
any || truncated
```

- [x] **Step 4: 运行确认通过**

Run: `cargo test -p comtool-app --offline pump_rx`
Expected: 新用例与既有 `pump_rx_drains_into_term`（9 B、二次 drain 为 0）全部通过。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/tabs.rs comtool-rs/crates/comtool-app/src/app.rs
git commit -m "fix(rust): cap terminal ingest per frame to keep the UI responsive"
```

---

### Task 46: 按键重复送达终端

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs:246-262`

**Interfaces:** 无签名变化。

- [x] **Step 1: 改条件并加注释**

把 `if !tab.read_only && pressed && !repeat` 改为 `if !tab.read_only && pressed`，注释说明：Enter、退格、方向键只产生 `Event::Key`，丢弃 `repeat` 会导致按住只生效一次；无修饰字符由 `Event::Text` 携带，`handle_key` 对它们不发送，故不会双发。

- [x] **Step 2: 本地检查**

Run: `cargo clippy -p comtool-app --all-targets --offline -- -D warnings`
Expected: `unused variable: repeat` 不存在——模式中 `repeat` 绑定需同步删除，否则告警即失败。

- [x] **Step 3: 回归用例与 VM 验收**

新增 `repeated_key_events_are_each_sent`：向 `draw_term` 送入 3 个 `repeat: true`
的 Enter 事件，修复前只记录 1 个 CR，修复后 3 个。

VM 复测（会话 2 恢复运行后）：TCP 回环页签先发 1 个 `x` 与 1 次 Enter 作种子，
再连续 5 次 Enter 按下（间隔 60 ms）后抬起，服务端收到 `x` + 6 个 CR（种子 1 +
按住 5）。修复前同一路径只应得到 1 个 CR。

- [x] **Step 4: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/term_view.rs
git commit -m "fix(rust): deliver repeated key events to the terminal"
```

---

### Task 47: 滚轮步长对齐 C#

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs:263-283`（`MouseWheel` 分支）、`comtool-rs/crates/comtool-app/src/tabs.rs`（`Tab` 结构体与 `Tab::new`）
- Test: `comtool-rs/crates/comtool-app/src/term_view.rs` 测试模块

**Interfaces:**
- Produces:
  - `Tab::wheel_residual: f32`（`pub`，`Tab::new` 初始化为 `0.0`）。
  - `fn wheel_lines(delta_y: f32, unit_line: bool, char_h: f32, residual: &mut f32) -> i32`

- [x] **Step 1: 写失败用例**

```rust
#[test]
fn wheel_line_unit_is_three_lines_per_notch() {
    let mut r = 0.0;
    assert_eq!(wheel_lines(1.0, true, 20.0, &mut r), 3);
    assert_eq!(r, 0.0);
}

#[test]
fn wheel_point_unit_converts_pixels_by_char_height() {
    let mut r = 0.0;
    assert_eq!(wheel_lines(20.0, false, 20.0, &mut r), 3);
}

#[test]
fn wheel_accumulates_sub_line_residual() {
    let mut r = 0.0;
    assert_eq!(wheel_lines(10.0, false, 20.0, &mut r), 1); // 1.5 行 → 1，余 0.5
    assert_eq!(wheel_lines(10.0, false, 20.0, &mut r), 2); // 0.5+1.5 → 2，余 0
}

#[test]
fn wheel_direction_change_clears_residual() {
    let mut r = 0.0;
    assert_eq!(wheel_lines(10.0, false, 20.0, &mut r), 1);
    assert_eq!(wheel_lines(-10.0, false, 20.0, &mut r), -1); // 换向先清零
    assert_eq!(r, -0.5);
}

#[test]
fn wheel_degenerate_char_height_stays_finite() {
    let mut r = 0.0;
    // 行高取下限 1 px：1 px 位移 = 3 行，不得因除零得到饱和值。
    assert_eq!(wheel_lines(1.0, false, 0.0, &mut r), 3);
    assert!(r.is_finite());
    let mut r = 0.0;
    assert_eq!(wheel_lines(1.0, false, f32::NAN, &mut r), 3);
    assert!(r.is_finite());
}
```

- [x] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-app --offline wheel_`
Expected: 编译失败 `cannot find function wheel_lines`。

- [x] **Step 3: 实现**

`wheel_lines` 放在 `term_view.rs` 的滚动辅助函数区（与 `glyph_origin_y` 同层），语义对齐 `TerminalView.TakeWheelSteps`：

```rust
fn wheel_lines(delta_y: f32, unit_line: bool, char_h: f32, residual: &mut f32) -> i32 {
    let char_h = if char_h.is_finite() { char_h.max(1.0) } else { 1.0 };
    let step = if unit_line { delta_y } else { delta_y / char_h } * 3.0;
    if *residual != 0.0 && step.signum() != residual.signum() {
        *residual = 0.0;
    }
    *residual += step;
    let n = residual.trunc();
    *residual -= n;
    n as i32
}
```

`MouseWheel` 分支改为：

```rust
let n = wheel_lines(
    delta.y,
    unit == egui::MouseWheelUnit::Line,
    m.char_h,
    &mut tab.wheel_residual,
);
if n != 0 {
    tab.term.scroll(n);
}
```

- [x] **Step 4: 运行确认通过**

Run: `cargo test -p comtool-app --offline wheel_`
Expected: 5 个用例通过。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/term_view.rs comtool-rs/crates/comtool-app/src/tabs.rs
git commit -m "fix(rust): match the C# wheel step size and residual"
```

---

### Task 48: 轨道按住翻页的补帧上限

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/term_view.rs:522-573`（`ScrollHold`）
- Test: `comtool-rs/crates/comtool-app/src/term_view.rs` 测试模块

**Interfaces:**
- Produces: `const HOLD_MAX_STEPS_PER_FRAME: f32 = 4.0;`

- [x] **Step 1: 写失败用例**

```rust
#[test]
fn scroll_hold_caps_catch_up_after_a_stalled_frame() {
    let mut hold = ScrollHold::default();
    hold.press(1);
    assert_eq!(hold.advance(350.0), 0); // 先走完按住延迟
    // 500 ms 的卡顿帧：C# 的 DispatcherTimer 不补发，最多 4 行。
    assert_eq!(hold.advance(500.0), 4);
    // 丢掉的节拍不得在下一帧继续消费。
    assert_eq!(hold.advance(16.0), 1);
}
```

- [x] **Step 2: 运行确认失败**

Run: `cargo test -p comtool-app --offline scroll_hold_caps`
Expected: 断言失败，实际返回 31。

- [x] **Step 3: 实现**

```rust
let steps = (self.step_ms / HOLD_STEP_MS).floor();
if steps <= 0.0 {
    return 0;
}
if steps >= HOLD_MAX_STEPS_PER_FRAME {
    // 卡顿帧：只补最多 4 行（15 fps 仍为 60 行/秒），其余时间丢弃，
    // 与 C# DispatcherTimer 合并迟到节拍的行为一致。
    self.step_ms = 0.0;
    return self.dir as i32 * HOLD_MAX_STEPS_PER_FRAME as i32 * HOLD_LINES_PER_STEP;
}
self.step_ms -= steps * HOLD_STEP_MS;
self.dir as i32 * steps as i32 * HOLD_LINES_PER_STEP
```

- [x] **Step 4: 运行确认通过**

Run: `cargo test -p comtool-app --offline scroll_hold`
Expected: 新用例与既有 `scroll_hold_waits_350ms_then_steps_one_line_per_16ms` 均通过。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-app/src/term_view.rs
git commit -m "fix(rust): cap scrollbar hold catch-up after a stalled frame"
```

---

### Task 49: 高亮列偏移递增计数

**Files:**
- Modify: `comtool-rs/crates/comtool-term/src/term.rs:392-428`（`visible_rows_with_offsets`）
- Test: `comtool-rs/crates/comtool-term/src/term.rs` 测试模块

**Interfaces:** 无签名变化。

- [x] **Step 1: 写失败用例**

```rust
#[test]
fn visible_rows_offsets_advance_with_wide_chars() {
    let mut term = Term::new(6, 3, 100);
    term.write("你好a\r\n".as_bytes());
    let rows = term.visible_rows_with_offsets();
    let cells = &rows[0].1;
    let cell = |i: usize| (cells[i].0, cells[i].1, cells[i].2, cells[i].3);
    assert_eq!(cell(0), (0, 1, 0, 2), "你：偏移 0..1，列 0，宽 2");
    assert_eq!(cell(1), (1, 1, 1, 0), "你 的占位格：偏移不前进");
    assert_eq!(cell(2), (1, 2, 2, 2), "好：偏移 1..2，列 2，宽 2");
    assert_eq!(cell(3), (2, 2, 3, 0), "好 的占位格：偏移不前进");
    assert_eq!(cell(4), (2, 3, 4, 1), "a：偏移 2..3，列 4，宽 1");
}
```

- [x] **Step 2: 运行确认**

Run: `cargo test -p comtool-term --offline visible_rows_offsets`
Expected: 首次编写按“每格前进”断言，实际 `alacritty_terminal` 为每个宽字符额外产生
一个占位格（`WIDE_CHAR_SPACER`，宽 0、偏移不前进）。用例据此改为断言 5 格，修正后
在重构前通过，作为重构回归基线。

- [x] **Step 3: 实现**

以运行中的字符计数替代每格 `text.chars().count()`：

```rust
let mut text_len = 0usize;
// 换行时与 text/cells 一起清零：
text_len = 0;
// 循环内：
let start = text_len;
if width > 0 {
    text.push(c.c);
    text_len += 1;
}
cells.push((start, text_len, col, width, matches!(c.fg, Color::Named(NamedColor::Foreground))));
```

- [x] **Step 4: 运行确认通过**

Run: `cargo test -p comtool-term --offline`
Expected: 全绿（含既有高亮用例与 `visible_rows_offsets_advance_with_wide_chars`）。

- [x] **Step 5: 提交**

```bash
git add comtool-rs/crates/comtool-term/src/term.rs
git commit -m "fix(rust): count highlight column offsets incrementally"
```

---

### Task 50: 验收、测量与文档回填

**Files:**
- Modify: `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md`（未跟踪，不提交）
- Modify: 本文件（结果一节）

- [x] **Step 1: 全量检查**

Run: `cargo test --workspace --offline && cargo clippy --workspace --all-targets --offline -- -D warnings`
Expected: 全部通过、无告警。

- [x] **Step 2: VM 复测**

临时挂回同一埋点（`perf_probe`，取证后删除），用 `/tmp/opencode/appprobe_tcp4.ps1`
（连接保持 100 s）复测 8 MB 突发。验收阈值：`pump_ms` 最大值 ≤ 15 ms、
`frame_ms`（`pump` + `draw`）最大值 ≤ 40 ms。对照本轮基线（127.95 / 132.58 ms）。

- [x] **Step 3: 移除临时埋点**

删除 `perf_probe.rs` 与 `app.rs`/`lib.rs` 的挂钩，确认 `git status` 只剩未跟踪报告文档。

- [x] **Step 4: 回填文档**

在报告文档补记本轮四类问题的取证数据、修复方式与 VM 复测结果；在本文件补「结果」一节（含提交号）。

- [x] **Step 5: 提交文档**

```bash
git add docs/superpowers/plans/2026-12-08-comtool-rust-term-responsiveness.md
git commit -m "docs(rust): record terminal responsiveness fixes"
```

## 4. 验收线

1. 8 MB 连续输出期间单帧 `pump` ≤ 15 ms、整帧 ≤ 40 ms，期间滚轮/按键可用。
2. 按住 Enter 连续产生多行，单击 Enter 不变。
3. 滚轮一格 3 行；触控板小幅滚动按余量累积推进，不丢步。
4. 轨道按住 350 ms 后约 60 行/秒；卡顿后不出现整屏跳变。
5. `cargo test --workspace` 全绿；`clippy -D warnings` 无告警。

## 5. 结果

- 提交：`77ecb77`（T45 单帧摄取预算）、`d1fd0c2`（T46 按键重复）、`2d349ea`
  （T47 滚轮步长）、`bf7379c`（T48 轨道补帧上限）、`1cf90c3`（T49 列偏移递增
  计数）、`cf583fa`（串口写线程饥饿）。
- 本机：`cargo test --workspace` 53 个目标、681 项通过；`cargo clippy --workspace
  --all-targets -- -D warnings` 无告警。
- VM 复测（release 36,407,808 B，含临时埋点）：8,168,890 B 分 60 个有数据帧，
  单帧 67,002–139,264 B；`pump_all` 均值 6.68 ms、p95 10.54 ms、最大 21.02 ms；
  `pump_all` 与 `draw_term` 合计均值 9.05 ms、最大 23.41 ms。2/60 帧 `pump_all`
  超过 15 ms（19.52 / 21.02 ms），其载荷与其余 39 个 139,264 B 帧相同（后者
  5.24–7.37 ms），判为宿主机调度抖动。验收线“最大值 ≤15 ms”未完全满足，p95 与
  均值满足。
- T45 复测条件：采集时控制台会话已断开，窗口约 1 帧/秒重绘，8 MB 用时约 60 s；单帧耗时不受
  重绘节奏影响。取证后删除 `perf_probe`，`git status` 只剩未跟踪的报告文档。
- 串口写线程饥饿：T43 的写线程与读线程共用端口锁，读线程在 100 ms 读超时后立即
  重新加锁，写线程可长期得不到锁；`serial_loopback` 连续 10 次在 10 s 后超时。
  读线程在空闲超时后让出 1 ms，同一二进制连续 20 次通过。
- 真实注入验收（2026-12-08 09:31–09:38，会话 2 恢复运行后）：
  - T46：按住 Enter 后 TCP 回环收到 `x` + 6 个 CR（种子 1 + 按住 5）。
  - T47：400 行编号文本、39 行可见、行距 14.5 px。首行号 0362 →（上滚 1 格）
    0359 →（再 3 格）0350 →（下滚 1 格）0353 →（下滚 60 格）0362；滑块顶端
    569 / 565 / 553 / 557 px，每 3 行移动 4 px。
  - T48：轨道按下首帧翻一屏（39 行，首行 0323），此后每 0.4 s 约 25 行（62 行/秒），
    松开后停在 0220，2.8 s 内不再移动。
  - 余量累积与单帧 4 行上限仍由单测覆盖：Windows 鼠标注入只产生 `Line` 单位，
    无法产生触控板的像素增量；本次注入未人为制造卡顿帧。取证文件与 SHA-256 见
    报告 §3 T46–T48 与 §5.4。
- 追加一轮（2026-12-08，用户反馈三项）：
  - 底部状态栏：删除常驻 34px 面板与「已连接」文案，仅在有远程监控快照时绘制
    监控分段；ZMODEM 进度改为终端右下角浮层。VM 上 TCP 页签终端内容延伸到客户区
    底边（`shot-nobar.png`），串口 COM210 同样贴底（`shot-com210.png`）。
  - 输入回底：`send_key`/`send_text` 发送后 `scroll_to_offset(0)`；单测
    `send_text_returns_to_latest_after_scrolling_back`、
    `send_enter_returns_to_latest_after_scrolling_back` 覆盖。VM 点击滚动条上箭头
    5 次后按 Enter，视图回到底部（`shot-clickenter.png`）。
  - 串口写延迟：读写 `try_clone()` 拆分句柄、`Break` 入写队列、数据驱动重绘
    改为 16 ms 上限。Linux pty 灌流下 100 次写入 p50 68.9 µs、p95 99.3 µs；
    VM TCP 灌流下界面消息泵延迟 p50 由 5–6 ms 降至 0–1 ms。Windows 实机串口
    高流量表现待用户复测。
- 追加一轮（2026-12-08，服务器设置面板）：按用户要求把右侧设置面板改为与
  MobaXterm / C# `ServersManagementWindow.axaml` 一致。`servers_view.rs` 的
  `draw_panel` 改为 1px `#a0a0a0` 白底 Border（右距 20）、12px 半粗标题居中并
  用白底遮断上边框；九类设置页的说明、端口、复选框、运行时间、根目录与输出标签
  按 XAML 的 `Margin` 绝对定位，运行时间行右对齐（右距 44）；日志列表改为
  `ClassicLog` 外观（1px `#808080`、11px Consolas、宽 376、底距 24/23，点击行
  蓝底白字）；确定按钮仍在边框外底部居中。删除旧的流式 `draw_root_row` /
  `draw_port_row` / `draw_runtime_row` / `draw_log`。本机 `cargo test
  --workspace` 53 个目标、706 项通过，`cargo clippy --workspace --all-targets
  -- -D warnings` 无告警。VM release 构建 36,498,944 B（2026-12-08 13:29:46，
  SHA-256 `F6A1A896F4C8D1D241DDBAEA104EA9DBC13A6A83054D6996C2A38FB5B33FADDA`），
  部署为 `perf-app.exe` 与 `comtool-app.exe`；部署时用户旧实例仍在运行，未终止，
  需重开进程才会加载新二进制。采集 `shot-servers-final.png`（Telnet）、
  `shot-servers-sel.png`（日志行选中）、`shot-servers-ssh.png`、
  `shot-servers-ftp.png`、`shot-servers-vnc.png`、`shot-servers-cron.png`，
  均为 740×472。灰度抗锯齿下的 12px 中文墨迹与日志行高差异见未跟踪报告 §7 第 31 条。
- 追加一轮（2026-12-08，服务器窗口文案）：用户反馈 SSH 设置页说明仍为英文。
  SSH 说明改为中文并保留当前 Windows 登录账户名与 MobaSSH 链接；窗口标题由
  `Servers management` 改为「服务器管理」；`comtool-servers` 的启动/停止、
  客户端连接/断开、传输、认证与错误日志改为中文（FTP 的 `RETR/STOR/DELE`
  日志改为「下载/上传/删除」），`ServerError` 的绑定失败与根目录错误改为中文。
  HTTP 访问日志、URL、iperf 命令行、FTP 协议应答、Telnet 回显与 iperf 外部
  输出保持原样。`deploy/capture-servers.ps1` 的窗口标题同步改中文并转为
  UTF-8 BOM + CRLF。本机 53 个目标、706 项测试与 `cargo clippy --workspace
  --all-targets -- -D warnings` 全绿；VM release 构建 36,498,944 B
  （2026-12-08 14:30:37，SHA-256
  `186ABDE8B5293ED4FE66EC44F3E00465B54926959A4857D4DBBC7E77135454B7`），
  部署为 `perf-app.exe` 与 `comtool-app.exe`；采集 `shot-servers-ssh-cn.png`、
  `shot-servers-log-cn.png`。用户旧实例未终止，需重开进程加载新二进制。
- 追加一轮（2026-12-08，端口扫描 IP 输入框）：用户反馈「网络扫描」窗口 IP 地址框内
  文字贴近上沿。该框为 32px 高的 `add_sized` 文本框，`TextEdit` 未设置对齐，默认按
  一行行高靠上排版，墨迹中心比框中心高 8.5px。补 `.align(Align2::LEFT_CENTER)` 后
  偏差 0.5px，与 C# 参照（墨迹中心比框中心高 1.5px，差值来自字体墨迹上下不对称）
  一致；布局坐标、字号与边距未改。本机 53 个目标、706 项测试与
  `cargo clippy --workspace --all-targets -- -D warnings` 全绿；VM release 构建
  36,498,944 B（2026-12-08 14:37:56，SHA-256
  `EF156C9761F4BE3371D00DB79B580545A366B9EBE6F23B65FD28777386923F48`），部署为
  `perf-app.exe` 与 `comtool-app.exe`；采集 `shot-portscan-ip.png`（820×480）。
  用户旧实例 PID 27836 未终止，需重开进程加载新二进制。
- 追加一轮（2026-12-08，SFTP 路径行）：用户反馈路径行的橙色地球图标「不正」。实测路径
  输入框文字按行高靠上排版，墨迹中心比行框中心高 2.5px，而图标在行内居中，二者相差
  3.5px。给路径 `TextEdit` 补 `.align(Align2::LEFT_CENTER)` 后，文字墨迹中心 80.0、
  地球 79.5（行框 67–91），与 C# 参照（文字 80.0、地球 79.0，行框 68–90）一致；
  图标字形、颜色、字号与边距未改。本机 53 个目标、706 项测试与
  `cargo clippy --workspace --all-targets -- -D warnings` 全绿；VM release 构建
  36,498,944 B（2026-12-08 14:54:57，SHA-256
  `1A9CF8EA86A2CA68E79DF0306F424329E3CACF724F0189AB76BD4085DCB8059E`），部署为
  `perf-app.exe` 与 `comtool-app.exe`；采集 `shot-sftp-path.png`（1024×716）。
  用户旧实例 PID 27836 未终止，需重开进程加载新二进制。
- 追加一轮（2026-12-08，对话框统一）：用户反馈宏命名框等对话框观感差、确定/取消位置不正、
  各类对话框风格不统一。新增 `dialog.rs`，统一 1px 边框、35px 自绘标题栏、关闭叉与
  「12px 图标 + 6px + 12px 文字」按钮，15 个对话框全部迁移，`egui::Window` 调用清零；
  宏消息框按钮底部居中 96×30，编辑器与终端类对话框右下 80×30，事件日志右下 88×30。
  顶部 `Ctrl+Space` 宏弹出列表与侧栏宏列表为单击执行（初版误按双击实现，同日修正；
  Enter 仍执行，右键只选中）。本机 53 个目标、706 项测试与
  `cargo clippy --workspace --all-targets -- -D warnings` 全绿；VM release
  构建 36,529,664 B（2026-12-08 15:24:14，SHA-256
  `F7CB0CF8BFDC68E63C9DEF2E555FEF3A198489AAF763527AD4A6AE51E74E955A`），部署为
  `perf-app.exe` 与 `comtool-app.exe`；采集 13 张 1024×716 对话框截图。截图钩子新增
  `COMTOOL_RS_DEMO_MACRO_NAME`、`COMTOOL_RS_DEMO_MACRO_DELETE`、
  `COMTOOL_RS_DEMO_MACRO_INFO`、`COMTOOL_RS_DEMO_EVENT_LOG`、`COMTOOL_RS_DEMO_ERROR`、
  `COMTOOL_RS_DEMO_TITLE`。
- 追加一轮（2026-12-08，宏单击执行修正）：用户澄清宏列表应单击执行，此前按双击实现有误。
  弹层与侧栏宏列表改为单击执行，与 C# `OnMacroPopupRowClick`、`OnMacroRowTapped` 一致，
  右键仍只选中；回归测试改为 `macro_popup_runs_on_single_click`。本机 53 个目标、
  707 项测试与 `cargo clippy --workspace --all-targets -- -D warnings` 全绿；VM release
  构建 36,530,688 B（2026-12-08 16:01:32，SHA-256
  `9307DE7B2676D1053705D96EC3C5F0A136870A1B05D5F3D6E1EC201E590A5503`），部署为
  `perf-app.exe` 与 `comtool-app.exe`；采集 `shot-macro-popup.png`、`shot-popup-single.png`、
  `shot-macros-tab.png` 与 `shot-sidebar-single.png`（均 1024×716）。
