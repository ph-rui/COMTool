# M4-WP5 宏界面实施回填

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.5 宏、§7 偏离 11）。

**计划:** `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp5.md`。

**背景:** C# 4.1.7 源码已丢失；4.1.8 为依据反编译产物重建并打补丁的版本。本报告的 C# 行为对照以该重建源码（`SessionSidebar.axaml.cs`、`MainWindow.axaml.cs`、`MainViewModel.Macros.cs`、`MacroFile.cs`）与运行结果为准。

## 提交

| 任务 | 提交 | 内容 |
|---|---|---|
| T1 | `010e529` | 宏状态、26 键名表、`FeedText`/`FeedKey` 录制语义、热键解析与占用判定、配置读写 |
| T2 | `863ce54` | 录制接入终端 Text/Key/Paste 三个输入点、录制横幅、停止后命名保存 |
| T3 | `7139b2e` | 侧栏宏页、录制入口、宏行、右键菜单、空闲态文案 |
| T4 | `46460ec` | 宏编辑器（560×400）、步骤编辑对话框（440×300）、热键下拉、步骤增删改 |
| T5 | `ecaab59` | 热键匹配与触发、`Ctrl+Space` 弹层（↑↓/Enter/Esc）、查找条与对话框期间屏蔽 |
| T6 | `b664283` | 导入/导出（`.mxtmacros`）、应用菜单宏子菜单、原生文件对话框、重名后缀 |
| T7 | `c52e1fc` `e22b715` `d201cea` `02d5f7a` + 本次 | 对话框期间终端输入屏蔽、对话框固定尺寸与录制横幅重绘；关键字暂存测试去时序竞态；评审修复（模态输入、宏 id 定位、监控停止阻塞）；标签配色校准；VM 验收与回填 |

## 本机验证

- `cargo test --workspace`：53 个测试目标，534 项通过，0 失败（`comtool-app` 143，其中 `macros_ui` 23 项）。
- `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- 全量测试首次重跑时 `pump_rx_highlights_keywords_and_flushes_pending` 偶发失败：旧断言要求 `err` 在 `pump_rx` 返回后仍留在暂存区，而 `feed` 与 `poll` 之间若被调度超过 `FLUSH_MS`（15 ms）就会立即补发。改为两种时序都断言不丢字节（`e22b715`），单测连续 5 次与全量重跑均通过。
- 依赖未新增；宏相关代码只使用既有 `serde`/`egui`/`rfd`（Windows）依赖。

## VM 构建（172.16.66.163，Server 2019）

- 命令（SSH 会话，非交互桌面）：
  `call D:\vsbt\VC\Auxiliary\Build\vcvars64.bat && set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
- 结果：源码 SFTP 同步后增量构建成功，`target\debug\comtool-app.exe` 复制至 `C:\Users\zhangrui\COMTool-Rust\comtool-app.exe`；评审修复后的构建大小 81,438,208 字节，时间 2026-12-03 00:32:56。
- 6 条 `dead_code` 警告为既有 Windows 专用路径（`sftp.rs`、`smoke.rs`、`sftp_pick_*`、`set_pane_prompt` 等），本 WP 新增代码无告警。
- 未终止 VM 上的 C# `COMTool.App.exe`（PID 33400），未操作 10.0.9.2；只按 PID 处理本进程与 `comtool-app.exe`。

## 验收环境与步骤

- 应用：`comtool-app.exe`（Rust，debug），会话 1，窗口 1920×1040；截图按主窗 `PrintWindow` 合成 1920×1080。
- 终端：`COMTOOL_RS_DEMO_OPEN=local` 打开的本地 ConPTY（cmd）。
- 配置：每次从空目录 `D:\Users\zhangrui\wp5cfg` 开始，避免旧宏与旧热键干扰。
- 脚本：`comtool-rs/deploy/capture-m4-wp5.ps1`；日志 `D:\Users\zhangrui\vm-m4wp5-log`。
- 自动化说明：VM 中文输入法会把 `SendKeys` 输入的字母当作组合串，文本一律经剪贴板粘贴；`WinCap::Click` 使用位图坐标，主窗位图相对屏幕偏移 (8,8) 已在脚本内扣除；原生文件对话框位于屏幕 (0,0)、960×540，按对话框内局部坐标点击「是/保存/打开」。

**最终脚本断言（`WP5-SUMMARY fail=0`，11 项 PASS）**

| 断言 | 结果 | 说明 |
|---|---|---|
| `record-macro-exists` | PASS | 录制停止后命名 `demo`，配置中存在该宏 |
| `record-steps` | PASS | `kinds=text,key` |
| `record-text` | PASS | `text=echo hi` |
| `record-return` | PASS | `key=RETURN` |
| `hotkey-seeded` | PASS | 写入 `F5` 后重启，配置读回 `F5` |
| `recording-cancelled` | PASS | 第二次录制取消后宏数量仍为 1 |
| `export-file` | PASS | 导出文件落盘 `D:\Users\zhangrui\wp5-export.mxtmacros`，70 字节 |
| `export-content` | PASS | 文件含 `demo` |
| `export-kept-memory` | PASS | 导出后配置中仍为 1 个宏 |
| `import-added` | PASS | 导入后名称 `demo|demo (imported)` |
| `import-steps` | PASS | 导入宏步骤 `text,key` |

评审修复（`d201cea`）后重新同步源码、构建并复跑同一脚本，上述 11 项断言仍全部 PASS，`WP5-SUMMARY fail=0`。标签配色校准（`02d5f7a`）后再次构建并复跑，仍为 11 项 PASS；本表 9 张截图均按最终配色重拍。

**界面路径**

1. 宏页 → `录制新宏` → 终端输入 `echo hi` 回车 → `停止` → 命名 `demo`；配置写入 `text` + `key=RETURN`。
2. 宏行右键：菜单 9 项按「重命名 / 编辑 / 复制 / 删除 / 分配快捷键 / 执行 / 创建桌面快捷方式(W)（禁用） / 导入宏(Y) / 导出宏(Z)」排列（见 `m4-wp5-menu.png`）。
3. 打开宏编辑器，步骤列表显示 `text` 与 `RETURN`，取消不写盘。
4. `Ctrl+Space` 弹层显示宏名，↑↓ 选择、Enter 执行、Esc 关闭。
5. 应用菜单 `宏 → 导出宏...`：先显示明文警告；「是(Y)」后打开原生另存为，写入文件。
6. 应用菜单 `宏 → 导入宏...`：选择同名文件后追加 ` (imported)`；重启后两个宏并存。
7. 分配 `F5` 后重启，按 `F5` 回放：终端出现命令行、`hi` 输出与新提示符（见 `m4-wp5-f5.png`）。

## 截图

1920×1080 合成图（主窗 `PrintWindow`），保存在 `docs/superpowers/plans/assets/`。

| 文件 | 内容 | 大小 | SHA-256 |
|---|---|---|---|
| `m4-wp5-naming.png` | 录制停止后的命名对话框：标题 `COMTool`、提示「请为此宏输入一个名称」、输入框已填入 `demo`，下方确定/取消 | 59,098 B | `044a82f28a62c1c3e8af0e735755fefb047f2af2d7004623615e0ff745e8dfd3` |
| `m4-wp5-menu.png` | 宏行右键菜单 9 项：重命名 / 编辑 / 复制 / 删除 / 分配快捷键 / 执行 / 创建桌面快捷方式(W)（禁用） / 导入宏(Y) / 导出宏(Z) | 64,963 B | `d33be46dbea8c6203407edd7b43fa3d3a69ece86537739182a44baee809fd79d` |
| `m4-wp5-macros.png` | 宏页：`已保存的宏` 下 `demo` 行，右侧 `F5` 热键标记；终端为本地 cmd 提示符 | 47,449 B | `40877a7ff39bcd8337c8d6ed7b938ed5cb2383ecc23868b3dfd52fc824c4cdc5` |
| `m4-wp5-editor.png` | 宏编辑器 `宏编辑: demo`（560×400）：步骤列表 `"echo hi"` 与 `RETURN`，右侧编辑/上方插入/下方插入/删除，底部快捷键 `<none>`、确定/取消 | 74,049 B | `79a42dedd88c7559d966770d576030d4655585214360eac1c9b8f483f0990b9b` |
| `m4-wp5-popup.png` | `Ctrl+Space` 弹层：标题「宏」、条目 `demo`、提示「↑↓ 选择, Enter 执行, Esc 关闭」 | 51,285 B | `af4f7e00a92090b86b536bdcbfa88d85ce49e5d8a93077de3a692f8fb0f882c1` |
| `m4-wp5-f5.png` | 分配 `F5` 后重启并按 `F5`：终端出现 `C:\Users\zhangrui\COMTool-Rust>echo hi`、输出 `hi` 与新提示符 | 50,939 B | `8dca8f6c1b27e719ec6408bc8659192294f20188c2da36b8e940a96f0130d93a` |
| `m4-wp5-recording.png` | 录制横幅：红色「● 正在录制新宏: 您在当前终端中键入的所有内容都将被保存。」与右侧「停止」按钮；终端显示 `echo banner` 及输出 | 60,126 B | `85439262139319949f8d2ba3c5d0bb95d16286a027bd7bad76bac21d7445572e` |
| `m4-wp5-export-warning.png` | 导出前的明文警告对话框：警告文案与「是(Y)」「否(N)」 | 61,475 B | `57f62de40bffd813100505bbe1c4d9017acbb249172b67899c6a7386b0b505a7` |
| `m4-wp5-imported.png` | 导入同名文件后的宏页：`demo` 与 `demo (imported)` 两行并存 | 49,047 B | `5f2c45a6239df44b30f89e4dc8dfe221a2d178d4ab10e02c9749867d7f5bbdb2` |

## 行为说明与偏离

- **宏行执行手势**：C# `OnMacroRowTapped` 为单击执行；Rust 按计划 Task 6 改为单击选中、双击执行，右键菜单另设「执行 "…"」项。单击执行在 egui 中与右键、选中态冲突，双击是明确的偏离项。
- **热键冲突提交顺序**：C# 先写步骤、再校验热键，冲突时步骤保留在内存、热键不分配；Rust 先校验热键，冲突时步骤与热键都不提交，对话框保持打开并提示「快捷键不可用（保留组合或已被其他宏占用），未分配。」，提示文案与 C# 相同（`MainWindow.axaml.cs:4859`）。
- **对话框期间终端输入**：C# 的宏对话框是独立窗口，键盘事件不会落到终端；egui 中对话框与终端同属一个 OS 窗口。验收时发现命名对话框输入 `demo` 的同时终端收到 `^Ademo`，已新增 `ComtoolApp::macro_modal_open()` 并接入 `input_enabled`（`c52e1fc`），`macro_dialogs_disable_terminal_input` 覆盖该判定；复测命名截图终端保持干净。
- **录制文本语义**：沿用 WP4 的 `text_is_recordable`（保留可打印字符与 `\t`、`\r`，丢弃 `\n`），与 C# `MacroRecorder.FeedText` 一致。`egui::Event::Text` 只来自 IME/剪贴板，Enter/Tab 只产生 Key 事件，因此 Text/Key 双路录制不重复；`Ctrl+V` 只产生 `Paste` 事件，已在 `term_view.rs` 补录制旁路。
- **录制步骤的尾部睡眠**：停止前若距最后一次输入不足阈值，步骤只有 `text,key`，没有尾部 `sleep`；本次最终运行即为 `text,key`。早期校准的配置中出现过手工插入的 `sleep` 步骤，录制尾部 `sleep` 未稳定复现，脚本按本次结果断言。
- **对话框尺寸**：C# `MacroEditorWindow` 560×400、`MacroStepEditorDialog` 440×300 为固定布局；Rust 改用 `fixed_size` 并居中锚定，步骤列表固定 120 px 高。原先按内容自适应会让按钮随步骤数漂移，既不符合 C#，也使坐标验收不稳定。
- **录制横幅绘制**：原实现用 `painter.add(RectShape)` 把底色插到文字之后，底色压住文字；改为 `egui::Frame` 包裹，横幅底色、红字与「停止」按钮同层绘制。
- **Windows 文件对话框**：Windows 使用 `rfd` 原生另存为/打开对话框；该调用在 UI 线程阻塞，窗口标题分别为「另存为」「打开」，位置为屏幕 (0,0)、960×540（VM 实测）。非 Windows 使用行内路径输入对话框（`MacroPathDialog`），为 Rust 补充路径，C# 无对应界面。
- **导入命名**：同名宏循环追加 ` (imported)` 直到唯一，与 C# `ImportMacrosText` 一致；导出默认文件名 `MobaXterm Macros.mxtmacros`、警告文案、成功提示均与 C# 相同。
- **配置兼容**：宏对象保留未知字段（`extra`），`steps` 与旧 `text` 字段并存；两边均以 `steps` 非空作为已迁移判据，交叉读写不二次迁移（WP4 已记录，本 WP 未改变）。
- **弹层条目**：已分配热键的宏在弹层中显示为 `demo [F5]`（校准截图可见）；本次交付图在写入热键前拍摄，显示为 `demo`，不影响条目与操作验证。

## 评审修复（`d201cea`、`02d5f7a`）

M4 全分支评审提出 1 项 Critical、3 项 Important 与若干 Minor，本 WP 相关项已处理：

- **输入屏蔽统一**：新增 `ComtoolApp::keyboard_captured()`，把连接设置、查找条、About、SSH 口令、删除确认、监控保存路径框、Zmodem 发送框与宏对话框一并纳入；终端输入与宏热键共用同一判据，避免逐个调用点遗漏。`keyboard_captured_covers_about_save_prompt_and_find` 覆盖 About、保存路径与查找条。
- **对话框模态性**：`egui::Window` 不阻止背景点击。新增 `macro_ui::block_background()`，用透明 `egui::Modal` 全屏层挡住侧栏、菜单与终端，宏窗口提升到 `Order::Foreground` 保持原外观。About 与监控保存路径框同样处理，About 改为居中锚定（C# 为 `ShowDialog`）。`macro_keys_blocked()` 复用 `keyboard_captured()`，宏对话框打开期间背景宏执行也被拒绝。
- **宏定位改为稳定 id**：`MacroEditor`、`NamePurpose::Rename`、`MacroConfirmKind::Delete` 保存宏 `id` 而非列表下标；对话框打开期间复制/删除/导入导致列表变化时，写回、重命名与删除仍指向原宏。`editor_writes_back_by_id_after_list_changes` 覆盖该路径。
- **步骤编辑写回**：步骤对话框「确定」改为按对话框自身的 `editing` 行写回（`MacroEditor::apply_step_editor`），不再使用可能已变化的 `selected`；`step_editor_writes_to_its_own_row_not_current_selection` 覆盖。
- **关键字大小写**：`comtool-zmodem` 的八条规则改用 `RegexBuilder::case_insensitive(true)`，与 C# `RegexOptions.IgnoreCase` 对齐；补 `ERROR`、`Failed`、`Permission denied`、`HTTPS://` 测试。
- **监控停止阻塞**：`MonitorHandle::stop()` 不再在 UI 线程 `join` 可能阻塞 5 s 的采集线程；已结束的线程回收，仍在运行的分离退出。`stop_does_not_block_ui_thread_on_slow_source` 用 400 ms 慢源断言停止耗时低于 100 ms。
- **切换 tab 的查找**：`FindState` 记录 `tab_id`，切换后在新终端重跑当前查询，避免把上一个终端的行号画到新终端。
- **命名框全选**：首次聚焦时按 C# `box.SelectAll()` 全选默认名称，输入即替换。
- **关闭录制目标 tab**：停止录制并进入命名保存流程（对齐 C# `MainWindow.axaml.cs:3245-3257`），`closing_recorded_tab_stops_and_offers_save` 覆盖。

- **标签配色**（原 Minor）：浅色未选中 `#ffffff`、`#b4b4b4` 边，选中为 `#4d4d4d→#1f1f1f` 竖向渐变加白字；深色标签条与未选中 `#2b2b2b`、`#404040` 边，选中 `#0f88eb` 加白字，均按 `ThemeLight.axaml` / `ThemeDark.axaml` 取值。egui `Button` 只支持纯色填充，浅色选中底色取渐变中点 `#363636`，属近似。WP2 与 WP5 的截图已按最终配色重拍；WP1、WP3 的截图保留各自里程碑时点。

## 计划内未完成项

- 无代码项。Task 7 Step 3 中「跨 tab 回放目标固定」由单测 `macro_execution_sends_to_captured_tab` 覆盖；「热键冲突提示」由 `assign_hotkey` 冲突单测与校准阶段界面验证覆盖；本轮最终脚本未重复点击这两条路径。
- 板端 Iperf 客户端、真实板端 `sz`、`172.16.66.48:23` telnetd、串口绿点为 M4 之外的硬件/环境遗留，不影响本 WP。
