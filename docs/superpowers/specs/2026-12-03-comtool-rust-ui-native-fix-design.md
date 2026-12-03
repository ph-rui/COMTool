# COMTool Rust UI 原生修复设计（字体清晰度 + C# 视觉对齐）

日期：2026-12-03
状态：设计评审通过，待实施计划
前置：M1–M4 功能对等已完成（HEAD `8ccf3c2`，分支 `feature/rust-port`）

## 1. 背景与目标

M4 完成后用户反馈两类问题：

1. UI 整体与 `COMTool-Avalonia-AOT`（C# v0.01）差距明显；
2. 界面与终端文字「发虚」。

2026-12-03 完成框架选型试验（Tauri 2 / Iced 0.14 两个一次性探针，见 §9 附录），
用户最终决定：**不换框架，留在 native（egui），就地修复问题**。

目标：

- UI 字体族、字号与 C# 一致（Microsoft YaHei UI，12px 基准），消除「发虚」的主要来源；
- 主窗口布局、图标、控件样式、对话框逐项对齐 C#（数值均出自 C# 源码）；
- 补齐终端字号配置与 Ctrl+滚轮缩放（C# 已有功能，Rust 未实现）。

非目标：

- 不改业务逻辑 crate（`comtool-core/conn/term 的 highlight 规则/keys/zmodem/sftp/net/servers`）的行为；
- 不做自绘无边框标题栏（列为 P2 可选项，见 §5.6）；
- 不处理硬件相关遗留（板端 Iperf、真实 sz、telnetd、串口绿点）。

## 2. 现状诊断（已证实）

| 问题 | 根因 | 证据 |
|---|---|---|
| UI 文字发虚、观感差 | egui 未注册字体：拉丁字符用内置 Ubuntu-Light（细字重），CJK 靠 eframe `system_fonts` 回退，字族/字重与 C# 不一致 | 全仓库无 `set_fonts`/`FontDefinitions`；eframe 0.37 默认 `system_font_fallback=true` |
| 终端文字略软 | `ab_glyph` 灰度光栅化无 hinting，14.5px 分数尺寸（字宽 7.97px）；C# 走 Skia 管线 | `comtool-term/src/fontmap.rs` `DEFAULT_SIZE_PX=14.5`；探针截图对比 |
| 窗口尺寸/布局 | Rust 默认 1280×800；C# 为 850×500、最小 500×320、居中 | `main.rs` vs `MainWindow.axaml` |
| 图标不符 | Rust rail 用 Unicode 符号（☰/⚙/SF）；C# 用 FontAwesome/Material/Phosphor 图标字体（黄星/橙扳手/蓝纸飞机） | `SessionSidebar.axaml` |
| 空态页 | 启动无 tab、空态页已实现（M2-WP3，`fresh_app_has_no_tabs` 测试），但样式（字号/按钮）未对齐 C# | `app.rs:2775-2785`；C# 空态 `MainWindow.axaml:169-190` |
| 控件样式 | egui 默认（蓝 hover、默认圆角/内边距）；C# 为白底+1px 灰边+3px 圆角+特定字号 | `AppStyles.axaml` |

## 3. C# 基准数值（出处）

以下数值为对齐目标，出处文件均在 `avalonia/src/COMTool.App/` 下。

### 3.1 窗口与字体

| 项 | 值 | 出处 |
|---|---|---|
| 默认窗口 | 850×500 | `Views/MainWindow.axaml:11-12` |
| 最小窗口 | 500×320 | 同上 |
| 启动位置 | 居中 | 同上 `WindowStartupLocation="CenterScreen"` |
| UI 字体 | Microsoft YaHei UI, Microsoft YaHei, DejaVu Sans | `Styles/ThemeLight.axaml:71` / `ThemeDark.axaml:87` |
| UI 基准字号 | 12 | `MainWindow.axaml:16` |
| 终端字体 | Consolas + "Microsoft YaHei UI" + 捆绑 NotoSansMonoCJK SC（回退链） | `Views/MainWindow.axaml.cs:2134-2143` |
| 终端默认字号 | 14.5 px（字宽 7.97px，对齐 MobaXterm 7.94px） | `COMTool.Core/Config/ComtoolConfig.cs:221` |
| 终端字号范围 | 8.0 – 48.0，步进 ±1，Ctrl+滚轮，全局生效并立即写 config | `MainWindow.axaml.cs:4199-4236` |
| 终端字号迁移 | `fontSizeRevision<2` 且 `fontSize==13.5` → 14.5 并置 revision=2 | `ComtoolConfig.cs:126-133` |
| config 键 | `terminal.fontSize` / `terminal.fontFamily` / `terminal.fontSizeRevision` / `terminal.implicitCrInLf` / `terminal.implicitLfInCr` / `terminal.syntaxHighlight` | `ComtoolConfig.cs TerminalConfig` |
| 窗口标题 | COMTool v0.01 | `MainWindow.axaml:18` |
| 窗口图标 | `Assets/logo.ico` | `MainWindow.axaml:17` |

### 3.2 主窗口布局

| 项 | 值 | 出处 |
|---|---|---|
| 标题栏高 | 35 px（`RowDefinitions="35,*"`） | `MainWindow.axaml:63` |
| 侧栏宽 | 260 px（`ColumnDefinitions="260,3,*"`，含 3px 分割条） | `MainWindow.axaml:95` |
| rail 宽 | 40 px | `SessionSidebar.axaml:8` |
| rail 图标 | 会话 `f005` #f2b01e；工具 `f7d9` #e8734a；宏 `f1d8` #2f7ed8；SSH 连接时追加 SFTP `f57d` #ff9800；均为 FontAwesome 16px | `SessionSidebar.axaml:25-66` |
| 侧栏标题 | 14 px | `AppStyles.axaml` TextBlock.SidebarTitle |
| 节标题（Sessions 等） | 11 px Bold，高 26 px，左内边距 8 | `AppStyles.axaml` SectionHeader |
| 会话名 | 12 px SemiBold | `AppStyles.axaml` SessionName |
| 会话详情 | 10 px | `AppStyles.axaml` SessionDetail |
| 新建会话按钮 | accent 底白字，11 px，padding 8,2，圆角 3 | `AppStyles.axaml` SidebarActionButton |
| 内容区左距 | 32 px（`Margin="32,0,0,0"`） | `MainWindow.axaml:107` |
| 空态 | 无 tab 时显示 “Select a session from the left / or click + to add a session”（12px，居中）+ 蓝色 + 按钮 | `MainWindow.axaml:169-190` |
| 标签条高 | 36 px，下沿 1px 分隔线 #8b99a8 | `MainWindow.axaml:246` |
| 标签 | 高 36（含边），MinWidth 112，padding 14,0,8,0，右边距 2，圆角 4,4,0,0；未选中白底 #b4b4b4 边；选中 #4d4d4d→#1f1f1f 渐变白字（Rust 取 #363636 纯色，M4 已定） | `AppStyles.axaml` TabItemBorder 等 |
| 标签类型图标 | 13 px；SSH #f0b429、串口 #43a047、Telnet #00897b、TCP #f57c00、Local #607d8b | `MainViewModel.cs:152-166` |
| 标签标题 / 关闭 | 标题 12 px；关闭 ✕ 10 px，16×16 按钮，hover #d9d9d9（选中 #5a5a5a） | `AppStyles.axaml` TabTitle/TabCloseButton |
| 宏状态横幅 | 高 26，#fff3f3 底，#e03131 上边线，文案 11 px #c92a2a，停止按钮 64×20 | `MainWindow.axaml:331-360` |
| 查找条 | 高 38，浮层；按钮宽 60/60/56，高 26 | `MainWindow.axaml` SearchBar |
| 终端与状态栏间 | 6 px 间隙 | `MainWindow.axaml:330` |
| 状态栏高 | 34 px | 同上 |
| 监控分段 | 1px 边框、圆角 2、padding 7,3；FontAwesome 图标 13px + 文本 13px | `MainWindow.axaml` MonSeg / `AppStyles.axaml:28-41` |

### 3.3 SFTP 面板

| 项 | 值 | 出处 |
|---|---|---|
| 工具栏 | 纯图标行（无文字），按钮 27×23，圆角 3，透明底，hover #d8e6f5，checked #cfe3f7 | `Views/SftpPane.axaml:8-35` |
| 工具图标 | FontAwesome 12 px：刷新 f021 #2e7d32、下载 f019 #1976d2、上传 f093 #1976d2、新建文件夹 f07b #f9a825、重命名 f044 #1976d2、删除 f014 #c62828、权限 f084 #f57c00 | `SftpPane.axaml:130-185` |
| 跟随链接/隐藏文件 | 复选框 | `SftpPane.axaml` |
| 侧栏卡片 | 圆角 3，内边距 6，1px 边框 | `AppStyles.axaml` SidebarCard |

## 4. 修复设计

### 4.1 字体管线（WP1）

1. **显式注册 egui 字体**（当前完全依赖 eframe system fallback）：
   - 启动时用 fontdb（`comtool-term::fontmap` 已有加载逻辑，扩展复用）按族名加载：
     - Proportional：`Microsoft YaHei UI`（Regular + Bold 两个 face，Bold 供 `Text::strong` 使用），后接现有内置字体兜底；
     - Monospace：`Consolas`，后接内置 Hack 兜底。
   - 非 Windows：不注册系统字体，保持内置字体 + system fallback（Windows 优先策略）。
   - 终端渲染路径（`term_view.rs` 的 `FontFamily::Name(...)`）改为引用已注册的族名，不再依赖 system provider 的解析顺序，保证确定性。
2. **UI 字号阶梯**（`ctx.style_mut` 设置 text_styles + 各控件显式 size）：
   - Body/Button 12；SmallText 11；Heading 14；
   - 局部覆盖：节标题 11 Bold、会话详情 10、标签图标 13、状态栏分段 11、标题栏 13。
3. **终端字号**：
   - `comtool-core::config::TerminalConfig` 增加 `font_size`（默认 14.5）、`font_family`（默认 "Consolas"）、`font_size_revision`（默认 1），serde 键与 C# 完全一致（`fontSize`/`fontFamily`/`fontSizeRevision`），未知字段仍走 `extra` 保持双向兼容；
   - 加载时执行 C# 同款迁移：revision<2 且 fontSize==13.5 → 14.5 并置 revision=2；
   - `FontSet` 的 `DEFAULT_SIZE_PX` 改为按 config 值构造；字号变化时重建 FontSet 并触发终端重布局（cols/rows 本就由 `term_view.rs:182-183` 按视口与字度量重算）。
4. **清晰度兜底（条件触发）**：WP1 完成后做 C#/Rust 同区域截图对比。若终端仍被判定发虚，执行子任务：终端字形 2× 超采样（ab_glyph 按 2 倍尺寸光栅化后 box 下采样到目标网格），仅改 `comtool-term` 光栅化路径，UI 不动。UI 文字若仍不满意，如实记录 egui 无 hinting 的上限，不再追加渲染 hack。

### 4.2 主窗口布局（WP2）

1. `main.rs`：窗口默认 850×500、`with_min_inner_size([500,320])`、居中；标题改 `COMTool v0.01`；窗口图标改用 C# `Assets/logo.ico`（转 RGBA 嵌入，`ViewportBuilder::with_icon`）。
2. **空态**：行为已对齐（无 tab 时显示空态，`fresh_app_has_no_tabs` 已覆盖），本期只对齐样式：两行 12px 文案居中 + 蓝色 + 按钮样式对照 C#（`EmptyState` 区块）。
3. **rail**：40px 宽，背景 `SidebarRailBackgroundBrush`（浅色 #e6e6e6 / 深色取 ThemeDark）；加载 C# 捆绑图标字体 `fontawesome6-solid.ttf`（仓库已有，OFL 许可，直接复用文件）；三个图标 16px，字形/颜色按 §3.2；SSH 会话激活时追加 SFTP 图标 f57d #ff9800（当前是常显的 "SF" 文本，改为条件显隐 + 图标字体）。
4. **会话列表**：总宽 260（rail 40 + 列表 220）；节标题 11px Bold 高 26；会话行 = 名称 12px SemiBold + 详情 10px；选中/hover 底色按 ThemeLight/ThemeDark 对应 brush 值落地。
5. **标签条**：36px 高，下沿 1px #8b99a8；标签 MinWidth 112、高 36（与 C# `TabItemBorder.Height=36` 一致，底部压住分隔线）、圆角 4,4,0,0、padding 左14/右8、右边距 2；类型图标 13px 按类型着色（§3.2 色值）；标题 12px；关闭 ✕ 10px；选中 #363636/#1f1f1f 白字（M4 已定，保持）；未选中白底 #b4b4b4 边；hover 关闭钮 #d9d9d9（选中 #5a5a5a）。M4 已校准的配色不动，补齐尺寸/圆角/图标。
6. **内容区**：左距 32px；终端区与状态栏间 6px 间隙。
7. **状态栏**：34px；监控分段盒（边框 + 图标 + 11px 文本），颜色按 theme.rs 既有映射，缺的 brush 补进 `theme.rs`。

### 4.3 控件与对话框（WP3）

1. **通用按钮样式**（egui widget style）：白底（深色主题对应色）+ 1px #b4b4b4 边 + 圆角 3px + 12px 文本 + 浅灰 hover；替换 egui 默认蓝 hover。深色主题取值自 `ThemeDark.axaml`。
2. **SFTP 工具栏**：改为纯图标行（27×23、透明底、hover #d8e6f5、checked #cfe3f7、图标 12px FA 着色按 §3.3）；「跟随链接/隐藏文件」复选框保留；tooltip 对齐 C#（如「刷新当前目录」）。
3. **对话框**逐项对照 C# 窗口（尺寸、字号、按钮排布、标题）：About、查找条（38px 浮层、按钮 60/60/56×26）、新建/编辑会话（ConnectionSettingsWindow）、宏编辑（560×400）、宏步骤（440×300）、删除确认、保存路径、Zmodem 发送。M4 已对齐的（宏对话框尺寸、模态遮罩）回归验证即可。
4. **独立窗口**（服务器管理、网络扫描、端口扫描、SFTP 查看器）：窗口尺寸/标题/控件样式对照 C# 同名窗口。
5. 新增样式数值全部写入 `theme.rs`（集中管理，附 C# 出处注释），不散落在各模块。

### 4.4 终端字号交互（WP4）

1. 终端区 Ctrl+滚轮：字号 ±1.0，钳制 [8, 48]（与 C# `AdjustTerminalFontSize` 一致）；
2. 全局生效：一次缩放应用到所有已打开终端（C# 行为）；
3. 立即写入 `config.json` 的 `terminal.fontSize`（与 C# 相同的持久化时机），重启恢复；
4. 字体族菜单项（C#「字体设置」写 `terminal.fontFamily`）：本期只保证 config 键的读写兼容与默认 "Consolas"，菜单入口与 C# 对齐可列入 P2（见 §7）。

### 4.5 主题

- 沿用 `theme.rs` 现有 brush 映射（M4 已按 C# 校准的不动），补齐 §3 中新增引用值（rail、hover、SFTP 工具栏、标签 hover、会话选中底色等），明暗两套都补。
- 终端 16 色 ANSI 调色板不动。

### 4.6 标题栏（决策点）

- 本期（P1）：保留系统原生标题栏，只改标题文本与窗口图标。理由：C# 实机外观为白底 + 标准窗口按钮，原生标题栏观感接近，风险最低。
- P2 可选项（本期不实施）：`decorations(false)` + 自绘 35px 标题栏（logo + 标题 + 置顶 pin + 最小化/最大化/关闭）。egui 0.37 具备 `StartDrag`/`BeginResize(ResizeDirection)`/`Close`/`Maximized`/`Minimized` 命令，技术可行；边缘缩放行为需在 VM 实测。WP2 完成后由用户看效果决定。

## 5. 行为变化清单（需用户知悉）

1. 终端支持 Ctrl+滚轮改字号并持久化（新增能力，对齐 C#）。
2. 窗口默认尺寸由 1280×800 改为 850×500（C# 同样不持久化窗口几何，每次启动均为 850×500，两边一致）。
3. 窗口标题由 "COMTool (Rust)" 改为 "COMTool v0.01"，图标改为 C# logo。

## 6. 验收方式

1. **对照截图**：每个 WP 在 VM 上同时截图 C# 与 Rust 同一界面。
   - C# 参照：临时实例方式（`COMTOOL_AVALONIA_CONFIG_DIR` 指向拷贝的 `%APPDATA%\COMTool-Avalonia` 配置，`COMTool-Avalonia-AOT\COMTool.App.exe`，CopyFromScreen 抓取，结束按 PID 终止）；**绝不触碰原实例 PID 33400**；
   - Rust：现有 `PrintWindow` 合成脚本（egui 窗口可正常抓取）。
2. **数值清单**：每屏一张表（字体族/字号/元素高度宽度/间距/颜色 hex），逐条标注 C# 出处；截图 + 清单回填 WP 报告。
3. **回归**：`cargo test --workspace` 全绿（现 534 项）；`cargo clippy --workspace --all-targets -- -D warnings`；config.json 与 C# 双向兼容复测（WP4 涉及 `terminal.*` 新键后必做）。
4. **字体清晰度**：WP1 产出 C#/Rust 同区域（UI 12px 中文、终端 14.5px 中英混排）4× 放大对比图，由用户判定是否触发 §4.1-4 的超采样子任务。

## 7. 分期

| WP | 内容 | 主要改动文件 | 验收 |
|---|---|---|---|
| WP1 | 字体管线 + 字号阶梯 + 终端字号 config 建模（读取/迁移/回写） | `main.rs`、`theme.rs`、`app.rs`、`comtool-core/config.rs`、`comtool-term/fontmap.rs` | 清晰度对比图 + config 往返测试 |
| WP2 | 主窗口布局：窗口尺寸/标题/图标、空态、rail 图标、会话列表、标签条、状态栏 | `main.rs`、`app.rs`、`sidebar.rs`、`tabs.rs`、`theme.rs`、新增图标字体资源 | 空态/有会话两态对照截图 + 数值清单 |
| WP3 | 控件样式 + SFTP 工具栏图标化 + 对话框/独立窗口对照 | 各 `*_ui.rs`/`*_view.rs`、`theme.rs` | 每窗口对照截图 + 数值清单 |
| WP4 | Ctrl+滚轮终端字号缩放 + 持久化 + 双向兼容复测 | `term_view.rs`、`app.rs`、`config.rs` | 缩放行为测试 + C# 互读互写 |
| WP5 | 全量回归、release 构建、全界面截图收口、报告 | 全部 | 534+ 测试、clippy、截图集 |

P2（本期不做，登记）：自绘无边框标题栏；终端字体族设置菜单（`terminal.fontFamily` 的 UI 入口）；`implicitCrInLf/implicitLfInCr` 行尾仿真。

## 8. 风险与约束

1. **egui 文字渲染上限**：ab_glyph 无 hinting，同一字体同一字号下锐度上限低于 Skia/DirectWrite。WP1 以对比图为准；不满意时终端可走 2× 超采样，UI 部分如实记录为已知差异。
2. **YaHei UI 为系统字体**：不随包分发（微软字体不可捆绑分发），仅 Windows 生效；Linux/mac 回退 Noto/DejaVu，观感不作承诺。
3. **字体族名解析**：fontdb 在 Windows 上对 "Microsoft YaHei UI" 的 face 选取（Regular/Bold 两个 face index）需在 WP1 加单测验证，避免选到 msyh.ttc 里错误 face。
4. **布局位移**：窗口尺寸与控件尺寸变化会使 M4 既有截图坐标全部失效，验收脚本坐标在 WP2 起重标定，旧截图归档不删。
5. **约束不变**：不运行 `cargo fmt --all`；10.0.9.2 不操作；C# PID 33400 不终止；依赖不新增（fontdb 已有；图标字体为 OFL 资产文件，非 crate 依赖）。
6. **`implicitCrInLf/LfInCr`**：Rust 未实现该两项行尾仿真（C# 有，默认关）。默认配置下两边行为一致，列为 P2。

## 9. 附录：框架选型试验记录（2026-12-03，一次性产物）

- 探针：`/tmp/opencode/ui-probe/`（本机）与 `D:\Users\zhangrui\ui-probe`（VM），tauri-probe / iced-probe，均已验证后清理进程，**不进入仓库、不作为产品代码**。
- 截图：Tauri 用 CDP `Page.captureScreenshot`（GDI/PrintWindow 抓 WebView2 为黑屏，不可用）；Iced 与 C# 参照用 CopyFromScreen。
- 结论：
  - 文字清晰度：Tauri（DirectWrite）≈ C#；Iced（cosmic-text，无 hinting）CJK 明显发虚；egui 现状介于两者之间偏虚。
  - 性能（VM 1920×1080 @100%，冷启动到窗口可见 / 稳定内存）：

    | 应用 | 构建 | 启动 | 内存 |
    |---|---|---|---|
    | C# COMTool.App | Release AOT | 1587 ms | 89.4 MB（运行中实例 231 MB） |
    | comtool-app（egui） | Release | 398 ms | 71.9 MB |
    | tauri-probe | Release | 667 ms | 29 + 87.3 MB（WebView2 子进程） |
    | iced-probe | Release | 746 ms | 61.5 MB |

  - 用户决策：不换框架，egui 就地修复（本文档）。
