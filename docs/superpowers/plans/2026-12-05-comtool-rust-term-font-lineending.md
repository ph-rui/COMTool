# 终端字体设置与行尾仿真（P2 收尾）

关闭路线图最后两项 P2：终端字体族设置、`implicitCrInLf` / `implicitLfInCr`
行尾仿真。C# 基准：

- `avalonia/src/COMTool.App/Views/MainWindow.axaml.cs`
  - `OpenTerminalContextMenu`（终端 Shift+右键菜单，19 项 + 4 分隔线）
  - `ShowTerminalFontDialogAsync` / `ApplyTerminalFont`（字体设置）
  - `ShowTerminalSettingsAsync`（实时终端重配置）
- `avalonia/src/COMTool.Connections/PtyLineEndingStream.cs`（行尾变换权威语义）
- `avalonia/tests/COMTool.Connections.Tests/LineEndingStreamTests.cs`（11 条用例）

## 范围与约束

1. 不新增 Rust 依赖；`config.json` 与 C# 双向兼容。
2. 菜单按 C# 顺序与文案排列，未实现项置灰；普通右键保持 C# 行为
   （有选区复制并清除选区，无选区粘贴）。
3. 行尾变换放在 Zmodem 解包之后、写终端之前（对应 C# `LineEndingStream`
   包在 `ZmodemStream` 外层）。
4. 字体族只替换终端主字体，CJK 回退链恒保留；字号范围 8–48。
5. 对话框按 About/宏窗口既有方式：`egui::Window` + `block_background` 模态，
   并登记到 `keyboard_captured`。

## 任务

### T1 行尾过滤器（comtool-conn）

- 新增 `crates/comtool-conn/src/line_ending.rs`：
  - `LineEndingOptions { implicit_cr_in_lf, implicit_lf_in_cr }`
  - `LineEndingFilter::{new, set_options, options, transform, finish}`
  - 块尾裸 `\r` 扣留到下一块；`\r\n` 跨块识别为一对；`finish` 结算扣留字节。
  - 两项都关且无扣留时整块直通。
- 单测移植 C# 用例：直通、两项同开、单独 CR、单独 LF、跨块 CRLF、
  扣留字节交付、运行中切换开关。

### T2 config 建模

- `comtool-core/src/config.rs` 的 `TerminalConfig` 增加：
  - `implicitCrInLf` → `implicit_cr_in_lf: bool`
  - `implicitLfInCr` → `implicit_lf_in_cr: bool`
  默认 `false`，未知键仍经 `extra` 保留。
- `config_roundtrip.rs` 把两个键从 `extra` 断言改为建模字段，校验序列化、
  反序列化与默认值；`fixtures/config-sample.json` 不变。

### T3 终端会话接入

- `Tab` 持有 `LineEndingFilter`；新建 tab 继承当前 config 开关。
- `pump_rx` 对 `zmodem.feed` 与 `zmodem.poll` 的输出做变换后再写终端。
- 连接状态转入 `Closed` 时 `finish` 结算扣留的 `\r`。
- 单测：裸 LF 补 CR 上屏、跨读块 CRLF 不产生空行。

### T4 字体族加载

- `FontSet::load_system_family_size(primary, size)`：
  - 首选族存在时用作主字体；不存在或为空时回落 `PRIMARY_FAMILIES`。
  - CJK 回退链始终加载（主字体与 CJK 同 face 时跳过重复）。
  - `load_system_size` 保留为无首选族入口。
- `create_app` 按 `terminal.fontFamily` + `terminal.fontSize` 加载。
- 单测：缺失族回落、已安装族命中主字体位。

### T5 Shift+右键终端菜单

- 新增 `crates/comtool-app/src/term_menu.rs`：
  - `Entry/Item/Action/State` 纯数据，单测锁定 19 项顺序、分隔线、
    启用条件、编码与语法高亮勾选。
  - 已接通：复制、复制全部、粘贴、查找、字体设置、语法高亮、执行宏、
    录制宏、Zmodem 收发、更改终端设置、编码。
  - 置灰：RTF 复制、终端显示子菜单、保存到文件、打印、录制终端输出、
    特殊命令、事件日志。
- `term_view::draw_term` 处理右键：Shift+右键开菜单，普通右键按 C# 复制/粘贴；
  点击终端收起菜单。

### T6 对话框与实时生效

- 新增 `crates/comtool-app/src/term_dialogs.rs`：
  - 字体设置：族列表与 C# `TerminalFontFamilies` 一致，字号 8–48。
  - 实时终端重配置：两项复选框与 C# 文案一致。
  - 对话框只改编辑副本，确定后回写 config。
- `ComtoolApp` 增加两个对话框状态，纳入 `keyboard_captured` 与模态背景。
- 确认后：
  - 字体：重新加载 `FontSet`、重注册 epaint 字体、写
    `terminal.fontFamily/fontSize`。
  - 行尾：写两个 `terminal.implicit*` 字段，并对全部 tab 立即生效。

### T7 验收与回填

- 本机：`cargo test --workspace` 全绿；
  `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- VM 重建部署；原 C# 实例 PID 33400 不触碰；C# 参照用临时实例并按 PID 终止。
- 截图：终端 Shift+右键菜单、字体设置对话框、实时终端重配置对话框；
  记尺寸、字节数与 SHA-256，生成对照图。
- 回填本计划结果、路线图 P2 状态与报告 §5/§7。

## 验收线

- 行尾变换与 C# `LineEndingStream` 逐字节一致（含跨块 CRLF 与 EOF 扣留）。
- 字体族设置对所有终端即时生效，重启后保持；CJK 回退不丢失。
- 菜单顺序、文案、启用条件与 C# 一致；普通右键行为一致。
- config 与 C# 双向读写不丢键；`implicit*` 为真值时 C# 能读到。
- 截图无悬停态、工具提示与遮挡窗口。

## 结果（2026-12-05）

- 代码提交 `9f364e2`；路线图与本计划随其后的 docs 提交。
- 本机 `cargo test --workspace` 53 个测试目标、578 项通过；
  `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- VM 原生构建并部署 debug 版（84,889,088 B，2026-12-05 04:54:39）；
  原 C# 实例 PID 33400 全程未触碰，C# 参照为临时实例并按 PID 终止。
- 行尾仿真：`line_ending.rs` 7 条单测覆盖直通、两项同开、裸 CR/LF、
  跨块 CRLF、扣留字节交付与运行中切换；`pump_rx` 2 条单测覆盖裸 LF
  补 CR 上屏与跨读块 CRLF 不产生空行。变换位于 Zmodem 之后、写终端之前，
  连接关闭时 `finish` 结算扣留的 `\r`。
- 字体族：`load_system_family_size` 命中已安装族时用作主字体，缺失族
  回落 `PRIMARY_FAMILIES`，CJK 回退链恒保留；对话框确认后重载字体集、
  重注册 epaint 字体并写入 `terminal.fontFamily/fontSize`。
- 双向兼容实测：把 C# 临时 config 的 `implicitCrInLf`/`implicitLfInCr`
  置 `true` 后重启 C#，重配置对话框两项均勾选（`shot-cs-term-settings-implicit.png`）；
  用相同 `terminal.implicit*` 结构的 config 启动 Rust，对话框同样两项勾选
  （`shot-term-settings-implicit.png`）。两侧键名与语义一致。
- 菜单：19 项 + 4 分隔线顺序与文案同 C#；复制/复制全部/粘贴/查找/
  字体设置/语法高亮/执行宏/录制宏/Zmodem 收发/更改终端设置/编码接通，
  RTF 复制、保存到文件、打印、录制终端输出、特殊命令、事件日志置灰。
  普通右键为有选区复制并清选区、无选区粘贴。
- 截图（Rust 1038×730，`/tmp/opencode/vm-rust-artifacts/`）：
  `shot-term-menu.png` 69,706 B `14b9bd1c6002b18df5bdbf35ace56cca87c9f6b3bd36781f7048a3c399950493`；
  `shot-term-font.png` 53,630 B `dcc0734e5ed61add92d95e00a9e5efb5690e8b2bc510fafb9b14e4d034d83bbc`；
  `shot-term-settings.png` 66,992 B `9501220c885de0b5e71917bd24a714dedef181332ebc4b47f8fff435d6440003`。
- C# 参照（临时实例，同一 1038×730 客户区与菜单位置）：
  `shot-cs-term-menu.png` 44,069 B `4014516ada15be7d99acab81eb3a61930db76d809bef9be6f1ab24d49c1bf78a`；
  `shot-cs-term-font.png` 420×202 7,690 B `b33a537e8937397d0f1fcbec773c42cde9e6bc5882e732ab9489d6e4d968c366`；
  `shot-cs-term-settings.png` 560×280 16,006 B `c38aa2bea59f72265b5237bb12028a2f0a78b6c504d911c60505cff4240d7e53`。
- 对照图：`ui-t16-term-menu-compare.png`（1038×1460，C#/Rust 整窗上下）、
  `ui-t16-term-font-compare.png`（420×368，客户区内容上下）、
  `ui-t16-term-settings-compare.png`（560×491，客户区内容上下），
  尺寸与 SHA-256 见报告 §5.3。
- 残余差异：egui 菜单比 Fluent 菜单窄约 77px，项距约 29px（C# 31px）；
  两家对话框客户区内容一致，egui 控件行高略小；C# 在 TCP 会话启用
  保存/打印/输出录制/特殊命令/事件日志，Rust 按本轮范围置灰。

