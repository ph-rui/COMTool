# UI 原生修复残余项对齐（T18–T35）

处理 UI 原生修复报告 §7 中仍可由代码对齐的差异：侧栏串口列表过滤、文本输入框
聚焦边框、终端菜单（尺寸、行高、配色与子菜单箭头）、两个模态对话框的行高/尺寸
及对话框内下拉框、数字框与复选框外观，并把输入控件样式推广到其余窗口，最后
按 C# XAML 常量对齐宏编辑与步骤编辑对话框的内部布局。T24 补齐数字框上下调节
按钮，T25 接入键盘 ↑/↓ 与鼠标滚轮调节，T26 对齐宏编辑列表尺寸与底行位置，
T27 对齐主窗口外壳（删除应用菜单、rail 折叠、标签脱离/换位与串口右键重连）。
T28 接通终端「终端显示」子菜单与 16px 滚动条，T29 接通终端输出录制、保存到
文件与事件日志，T30 接通「特殊命令」子菜单（SSH 信号、串口 Break 与控制字节），
T31 接通 RTF 复制与打印（Win32 `CF_RTF`、PowerShell 系统打印对话框），
T32 按 C# 客户端像素坐标重排网络扫描与端口扫描窗口，T33 按 C# `ConfirmDialog`
重绘移除会话确认框并补齐四段文案与密码备注，T34 按 C# `SshPasswordDialog`
把 SSH 密码框改为独立视口并补齐 `●` 掩码与 Remember/写盘路径，T35 增加
用户名补录（`SSH login` 形态）与空密码 `none` 认证；T36 按 C# `SftpPane.axaml`
重绘 SFTP 底部「远程监控」通栏开关，T37 按 C# `MainWindow.axaml` 的 `MonSeg`
模板与 `MainViewModel.Monitor.cs` 重绘状态栏监控分段；T38 按 C# `TerminalSmoothPager`
实现按住滚动条翻页区的连续逐行滚动。
其余环境项（1px 阴影、hinting、非 Windows 字体、debug 构建等）保持原披露。

## 范围与约束

1. 不新增 Rust 依赖，不修改 `config.json` 字段与语义。
2. 串口过滤只影响侧栏显示，不删除配置中的串口会话。
3. 聚焦边框颜色、菜单尺寸与对话框行高以 C# 源码和临时实例截图为依据。
4. 每步保持本机 `cargo test --workspace` 与
   `cargo clippy --workspace --all-targets -- -D warnings` 全绿。
5. VM 上不触碰 C# 原实例 PID 33400；参照实例与 Rust 实例均按 PID 终止。

## 串口列表过滤

C# `MainViewModel.LoadSessions`（`MainViewModel.cs:486-526`）在扫描成功时只显示
`config.PortMap.Keys` 中存在的串口，扫描失败时保留全部记忆会话。Rust 对齐方式：

- `comtool-conn/src/serial.rs` 新增 `try_list_serial_ports() -> Result<Vec<(String, String)>, String>`；
  原 `list_serial_ports()` 保留为失败返回空表的包装。
- `ComtoolApp` 新增 `ports_scan_succeeded` 与 `port_scan_rx`：启动时同步扫描一次，
  之后每 2 秒在后台线程扫描（对齐 C# `RefreshPorts` 的 `DispatcherTimer`）。
  扫描成功才更新端口表并置 `true`；失败保留旧表，`ports_scan_succeeded` 不回退
  （对齐 C# `PortScanSucceeded` 的「至少成功一次」语义）。
- `sidebar::build_sections` 在 `ports_scan_succeeded` 为真时按
  `session.port`（空则回退 `session.serial.port`）大小写不敏感过滤。配置与会话
  不删除，设备重新出现后自动恢复显示。
- 新增单测 `serial_sessions_filtered_when_scan_succeeded`，覆盖成功过滤、失败保留、
  成功但无端口三种分支。

## 输入框聚焦边框

C# TextBox 聚焦边框为 2px `#0078d7`（`AppStyles.axaml` TextBox focus）。egui 0.37
的 `DefaultStyle` 在 `WidgetState::Active` 时直接取 `Visuals::selection.stroke` 作为
`TextEdit` 边框（`theme/default_style.rs:129-137`），因此在 `theme.rs` 设置：

```rust
v.selection.stroke = egui::Stroke::new(2.0, rgb(0x0078d7));
```

主题单测新增该字段断言。副作用是选中态可选择文本的前景色同步变为 `#0078d7`，
与报告原先的披露一致，不额外扩散修改。

## 终端菜单

C# Fluent 菜单像素实测外框 232×615px（左/右/上边框 `#747474`）、项中心距 30px、
分隔线两侧相邻项中心距 39px。调整 `term_menu.rs`：

- 内容宽 218（egui `Frame::popup` 内边距 6 + 1px 边框 → 外框 232）。
- `item_spacing.y = 0`、`interact_size.y = 30`，按钮自身最小高度即 30。
- 分隔线改为自绘 1px `#919191`，左右各缩进 12px，上方留 5px、下方留 3px，
  使相邻项中心距为 39px 且分隔线落在 C# 的行间位置。
- 弹层单独设置 `Frame::popup` 的底色 `#f2f2f2`、边框 `#747474`、圆角 4，
  不改全局 `window_fill`，其余界面不受影响。

实测（1038×730）：外框 x 600–831、y 100–715，即 232×616（C# 232×615）；
19 个文字行中心与 C# 偏差 ≤1px，4 条分隔线偏差 1px，分隔线左右端点 x 613/818
与 C# 相同。

子菜单箭头：C# 为 8×16、2px 细折线，egui 默认画实心三角。`term_menu.rs` 新增
`chevron_atom()`，按 16×16 图标位自绘折线（半宽 3、半高 7、1.3px 描边），替换
`SubMenuButton` 的默认右箭头。实测箭头外接矩形 x 812–819、y 300–315，与 C# 相同。

## 字体设置与实时终端重配置对话框

C# 源码出处：

- 字体设置：客户区 420×202（`MainWindow.axaml.cs:5934-5937` `ClientSizedWindow`），
  控件 32px 高、行距 44px，字号输入框宽 118px，按钮 80×30。
- 重配置：`Width=560`、`Height=280`（`MainWindow.axaml.cs:3844-3853`），
  `StackPanel` 外边距 20、间距 12，复选框行高 32、标题 14px Bold。

`term_dialogs.rs` 改动：

- 字体对话框 `.default_width(420)`、`item_spacing.y = 12`、`interact_size.y = 32`、
  字体下拉宽 218、字号输入框 118×32、按钮 80×30、内容外边距 20。
- 重配置对话框 `.default_width(560)`、`item_spacing.y = 12`、`interact_size.y = 32`、
  按钮 80×30、内容外边距 12。
- 两个对话框不再使用 `fixed_size`（egui 非可缩放窗口会忽略其最小/最大高度，
  仅宽度生效），改由控件尺寸与间距决定内容高度，并用底部留白补齐到 C# 高度。

实测客户区内容高度：字体 201px（C# 202px），重配置 279px（C# 280px）；
各文字行相对位置与 C# 偏差 ≤2px，按钮行 ≤1px。

### 对话框输入控件外观

C# Fluent 实测：下拉框与数字框白底、1px `#666666` 描边；下拉箭头为 12×6、
1px 细折线；复选框 18×18，未勾选白底 `#666666` 描边，勾选为整块 `#0078d7`
填充加白色勾。egui 的下拉框与数字框复用 `Button` 的 `weak_bg_fill`，复选框
填充取 `widgets.*.bg_fill` 且勾选线与文字同色，无法只改勾选色。

`term_dialogs.rs` 改动：

- `with_field_style`：仅在闭包内把 `widgets.{inactive,hovered,active}` 改为白底、
  1px `#666666` 描边、2px 圆角，之后恢复原 `Visuals`；只影响下拉框与数字框，
  不影响按钮与其余界面。
- `combo_chevron`：通过 `ComboBox::icon` 自绘 12×6 细折线箭头。
- `checkbox_row`：自绘 18×18 复选框与文字；未勾选白底灰边，勾选整块 accent
  蓝底加 2px 白勾；文字沿用 `TextStyle::Body` 与主题文字色。
- T21 交付时未实现 C# 数字框右侧上下调节按钮，DragValue 居中显示数值；该差异由 T24 补齐。

实测：下拉框边框 rgb(102,102,102)、箭头 12×6 且中心与 C# 一致；勾选框蓝底
rgb(0,120,215) 与白色勾；未勾选为白底 `#666666` 描边。两个对话框的控件位置
与 C# 偏差 ≤2px。

## 输入控件样式推广（T22）

- 新增 `comtool-app/src/field_style.rs`，把 `with_field_style`、`combo_chevron`、
  `checkbox_row` 从 `term_dialogs.rs` 移入共享模块；各窗口只在闭包内临时覆盖
  `Visuals` 并恢复，不改全局 `WidgetVisuals`。
- 接入：新建连接（`conn_type`/`port_combo`/`tcp_mode` 下拉框，
  `rts`/`dtr`/`remember_password`/`tcp_auto_reconnect` 复选框）、宏编辑与步骤编辑
  下拉框/数字框、SFTP 冲突提示复选框、服务器设置文本框/数字框/复选框。
- 实测：连接对话框下拉框与复选框边框 `#666666`、复选框 18×18；宏编辑快捷键
  下拉框箭头 12×6，外接矩形与 C# 相同；`shot-t22-term-font.png` 与 T21 截图
  SHA-256 相同，终端对话框无回归。

## 宏编辑与步骤编辑布局（T23）

C# 出处：

- `MacroEditorWindow.axaml`：`Width=560`、`Height=400`、`Grid Margin="12"`、
  名称行 `0,0,0,8`、列表列 `*`、右列 `Auto` 间距 6、底行 `0,10,0,0`；
  右侧按钮 `MinWidth=132`、快捷键下拉 `Width=140`、底部按钮 `Width=80`。
- `MacroStepEditorDialog.axaml`：`Width=440`、`Height=300`、`Grid Margin="14"`、
  子面板 `Margin="24,0,0,0"`、间距 8/6、数字框 `Width=90/120`、按钮 `Width=80`。

`macro_ui.rs` 改动：

- 宏编辑：名称行下补 6px、底行上补 7px（egui 已推进 8px 行距，合计为 C# 的
  8/10px）；列表白底、1px `#b4b4b4` 边框、内边距 1，行高 40、选中 `#99c9ef`、
  文本左距 15；右侧按钮 132×29 间距 6，快捷键下拉 140×32，底部按钮 80×29。
  egui `Button` 的高度受 `interact_size.y` 控制，右侧列与底部按钮闭包内设为 29。
- 步骤编辑：内容外边距 6（窗口）+ 8、子面板缩进 24、控件高 32，数字框 90/120、
  按钮 80×29，移除多余分隔线；文本框由多行改为单行。按钮行前补 4px
  （上一个单选项已推进 8px），合计 12px。
- `field_style.rs` 新增 `radio_row`：20×20 圆形、未选中白底 1px `#666666`、
  选中 `#0078d7` 圆环加白色圆心。宏步骤四个单选项与端口扫描两个单选项改用该控件。端口扫描窗口未取得截图，
  该处只有代码验证。
- `app.rs` 新增 `COMTOOL_RS_DEMO_MACRO_STEP=1`，与 `COMTOOL_RS_DEMO_MACRO_EDIT=0`
  同用时首帧打开首行步骤编辑。

实测（1038×730）：

- 宏编辑：列表 392×305（C# 394×308，T26 已修正为 394×308）、行高 40、选中 40、右侧按钮 132×29
  间距 6、快捷键下拉 140×32、底部按钮 80×29；相对位置偏差 ≤3px。
- 步骤编辑：窗口总高 331（标题栏 31、客户区内容 300）；客户区文本框 382×32
  位于 (41,54)、数字框 90×32 位于 x=134、四个单选项圆心 y 偏差 ≤1px、
  按钮 80×29 位于 y=258；客户区内容与 C# 偏差 ≤2px。

## 数字框上下调节按钮（T24）

C# 出处：

- 默认 Fluent 模板：高 32，右侧两个 `MinWidth=34` 并排按钮，箭头为 16×8 折线；
  字体对话框源码 `Width=120`（`MainWindow.axaml.cs:5930-5937`）。
- `ServersManagementWindow.axaml:110-222` 的 `ClassicNum`：60×22、右侧 18px 列
  竖排两半、列底 `#e1e1e1`、分隔线 `#a0a0a0`、8×4 三角 `#404040`、外框 `#7a7a7a`。

`field_style.rs` 改动：

- 新增 `Numeric` trait（`u16`/`u32`/`i32`/`f64`）、`NumField<T>` 与
  `numeric_field`。整体自绘外框、按钮列、分隔线、箭头与悬停底色；值区为无框
  单行 `TextEdit`，输入即时解析并把数值钳制到 `[min,max]`，失焦后非法文本回退当前值，
  按钮点击丢弃编辑中的旧文本。
- Fluent：高 32、两个 34px 并排按钮、16×8 折线箭头（1.5px `#303030`）、分隔线
  `#666666`、聚焦 2px `#0078d7`、圆角 4。
- `ClassicNum`：60×22、右侧列宽 18、直角，列底、分隔线、三角与外框配色同上。
- 接入：字体设置字号 120；宏步骤「按键之间的延迟」90、「睡眠」120；服务器
  窗口 6 个调用点 60（`draw_port_row`、`draw_runtime_row`、FTP、Telnet、VNC 端口、
  VNC HTTP 端口）。

实测：

- 字体对话框（1038×730）：数字框外框 120×32，值区 52、两个按钮 34 与 33（C# 51、34、34），
  箭头外接 16×8；对照图 `crop-t24-font-num-compare.png`。
- 步骤编辑（1038×730）：90 宽数字框值区 21（C# 22），高 32，箭头 16×8；
  对照图 `crop-t24-step-num-compare.png`。
- 服务器 TFTP（740×472）：端口框 60×22、列 18，三角在 200 灰度阈值下外接 8×4；
  放大图 `crop-t24-classic-num.png`。
- 未取得当前版本 C# 服务器窗口截图，经典样式按 XAML 常量核对；箭头与三角为
  自绘几何图形，抗锯齿边缘与 C# 的 Skia 光栅化存在细微差异。

## 数字框键盘与滚轮调节（T25）

C# `NumericUpDown` 的键盘与滚轮行为：

- 值区聚焦时 ↑/↓ 按步进增减；滚轮在指针悬停时按步进增减。
- 本项只补调节入口，不改 T24 已对齐的外观。

`field_style.rs` 改动：

- `numeric_field` 在值区聚焦时于 `TextEdit` 处理前用 `count_and_consume_key`
  消费 ↑/↓，按 `step` 增减并钳制到 `[min,max]`；不消费时 `TextEdit` 会把光标
  移到行首/行尾。
- 指针悬停且未被其它图层遮挡时读取本帧 `Event::MouseWheel`：`Line`/`Page`
  每个事件一档，`Point`（触控板/高精度）按 40 点累计成档；处理后清空
  `smooth_scroll_delta.y`，避免父级滚动区域重复响应。
- 新增单测 `wheel_points_accumulate_to_whole_notches`，覆盖正负累计、跨帧余量
  与整档进位。

实测（VM 会话 1，字体字号框）：14.5 →（↑×3）16 →（↓×5）13.5 →
（滚轮上×2）14.5 →（滚轮下×4）12.5；调节后光标仍在原字符位。对照图
`crop-t25-num-input.png`（614×690，SHA-256
`ed507aff25abf7c17264a0bc5659fbddaa7139e9ac3f8e162c1a7a9fb888923f`）。

未测：触控板 `Point` 事件仅由单测覆盖，未在真实触控板设备上采集截图。

## 宏编辑列表尺寸（T26）

C# `MacroEditorWindow.axaml` 客户区 560×400：列表外框 394×308，右列按钮
132×29、间距 6，列表与按钮列间距 7，底行 `Margin="0,10,0,0"`。

`macro_ui.rs` 改动：

- 列表与右列 `item_spacing.x` 由 10 改为 7。
- 列表宽度预留由 142 改为 140，列表外框 392→394。
- 高度预留由 46 改为 43，列表外框 305→308；底行随之下移 2px。

实测（VM 会话 1，`shot-t26d.png`）：列表外框 394×308，与 C# 相同；快捷键
下拉 140×32、右列按钮 132×29、底部按钮 80×29；底行按钮 y 与 C# 偏差 ≤1px。
客户区 558×400（C# 560×400），2px 差异来自 egui 窗口 1px 边框。对照图
`crop-t26-macro-edit.png`（1158×426，SHA-256
`b1cb1f2b0bb0fc3a5fd20f621e363100463e6293420b5c4f2dba66fa1b79a498`）。

录制宏可用性复核：C# 串口、SSH、Telnet、TCP 与本地终端 tab 创建时均设置
`Terminal`，`CanToggleRecording` 要求 `SelectedTab?.Terminal` 非空；Rust 侧栏与
终端菜单以活动 tab 存在为条件，两者等价。报告 §7 原先「TCP 会话下 C# 禁用
录制宏」的表述有误，已更正；本项无代码改动。

## 主窗口外壳（T27）

C# `MainWindow.axaml:244-251` 的标签条只有 `TabStripGrid` 的指针事件，没有
应用菜单按钮，也没有标签条级右键菜单。主题与 About 在标题栏右键菜单，查找与
语法高亮在终端右键菜单，宏入口在侧栏宏页。

- 删除 `app_menu.rs`（`☰` 菜单与标签条右键菜单），`lib.rs` 移除模块声明；
  `scheme_label` 迁入 `term_menu.rs`。
- rail 图标点击：面板已展开且为当前页时收起，否则切页并展开
  （C# `OnRailTabRequested`）；SSH 浏览器图标在浏览器页已展开时收起，否则
  选中当前或最近一个已连接 SSH 标签并展开（C# `OnSshBrowserRequested`）。
  rail 高亮仅在面板展开且该页选中时出现。
- 折叠时侧栏只保留 40px 轨道，隐藏 3px 分隔条，内容列左距 32→8
  （C# `ApplySidebarMode`）；`sessionSidebar.visible` 读入并写回配置。
- 标签双击脱离为独立窗口（850×500，min 500×320）；关窗时在线标签回到标签条
  并选中，断线标签移除。独立窗口用 `show_viewport_immediate` 渲染，终端绘制
  与主窗口共用；查找条只作用于主窗口活动标签。
- 标签拖动换位；标签 tooltip 改为 “Double click to detach as a window”；
  串口标签右键 “Reconnect now” 在断线时启用（C# r67）。
- 新建会话菜单补 14px FontAwesome 类型图标与固定颜色（串口 `f1e6` `#43a047`、
  SSH `f084` `#f0b429`、Telnet `f120` `#00897b`、TCP `f0ac` `#f57c00`、
  本地 `f108` `#607d8b`）。

实测（VM 会话 1，1038×730）：`shot-t27-tabbar.png` 标签条无菜单按钮；
`shot-t27-rail-collapsed.png` 折叠后 rail 0–39 为 `#e6e6e6`、内容列起点 48；
`shot-t27-sftp-collapsed.png` 与 `shot-t27-sftp-reopened.png` 验证 SSH 浏览器
图标点击收起/再展开；`shot-t27-detach.png` 双击标签后主窗口空态，SHA-256 与
T15 空态截图相同。拖动换位、脱离窗口内容与串口右键菜单启用态未采集截图，
由代码与单测核对。

## 终端显示子菜单与滚动条（T28）

C# 出处：

- `BuildDisplayMenuItem`（`MainWindow.axaml.cs:6952-6979`）：「终端显示」6 项顺序为
  重置终端输出、清除终端回滚、设置终端标题、切换终端滚动条、全屏终端（F11）、
  只读终端；只读项设置 `IsChecked`。
- `SetTerminalTitleAsync`（6757-6819）：客户区宽 340，输入框 280，按钮 80×30，
  外边距 20，间距 12；确定时 `Trim` 后非空才写标题。
- `ToggleTerminalScrollBar`（6844-6872）与 `ApplyTerminalScrollBar`（2287-2323）：
  滚动条宽 16，默认常显；关闭时 `Width=0` 让终端重新分列。Fluent `ScrollBar`
  模板轨道 `#ededed`、滑块 `#bdbdbd`、箭头 `#bcbcbc`。
- `OnTerminalReadOnlyGuard`（6655-6670）与 `PasteNormalizedAsync`（10391-10397）：
  只读时拦截终端 KeyDown，所有粘贴入口在写入 pty 前返回。
- `ToggleFullScreen`：进入时记录窗口是否最大化，全屏隐藏标题栏，退出恢复原状态。

Rust 改动：

- `term_menu.rs`：6 项映射到 `Action`；只读项按 `read_only` 显示选中底色；只读时
  「粘贴」置灰；子菜单使用与顶层相同的 `MenuConfig`（`#f2f2f2` 底、1px `#747474`
  边框、圆角 4、上 2px/其余 6px 内边距）。
- `app.rs`：动作落到 `reset_output`（RIS）、`clear_scrollback_and_screen`
  （`Grid::reset::<Color>()`）、`TitleDialog`、`scrollbar_visible`、
  `toggle_fullscreen` 与 `read_only`；F11 在终端输入前消费，全屏跳过标题栏与
  边缘缩放。
- `term_view.rs`：可见时右侧让出 16px 并按新宽度重算 cols/pty；滚动条轨道铺满
  16px，滑块 8px 居中圆角 3，上下各 16px 箭头按钮为 1px 折线；箭头单击一行、
  轨道单击一屏、拖动滑块定位。只读时拦截 `Text`/`Key`/`Paste` 事件。
- `term_dialogs.rs`：新增 `TitleDialog`，内容常数与 C# 相同；`tabs.rs` 增加
  `read_only`/`scrollbar_visible` 标签字段；`theme.rs` 增加滚动条三色。
- `deploy/interactive-shot.ps1`：新增客户端坐标点击序列 `-Clicks`（含普通右键与
  Shift+右键）与 `RClick`；本机 runner 脚本绕开计划任务命令长度上限。

实测（VM 会话 1，1038×730）：

- 滚动条 x 1012–1027（16px），轨道 rgb(237,237,237)，滑块 rgb(189,189,189)
  宽 8px（x 1016–1023，y 90–660），箭头外接 8×6（上 y 76–81、下 y 669–674）。
- 子菜单外框 232×190（x 466–697、y 299–488），6 行文字中心行距 30，底色/边框
  与主菜单一致；6 项均启用。
- 隐藏滚动条后黑色终端区由 295–1011 扩到 295–1027，网格按 16px 重算。
- 标题对话框外框 340×189（含 egui 标题栏 32），输入框 280×32 位于 (376,356)，
  按钮 80×30 位于 y=401–430。
- 只读后重新打开菜单：只读项显示选中底色，「粘贴」置灰。

未测与残余：F11 全屏态、深色滚动条未采集截图（按住滚动条连续翻页见 T38）；C# 只读项
`IsChecked` 未设 `ToggleType`，Fluent 不显示勾选标记，Rust 以选中底色表示；
标题对话框因 egui `Window` 边框内边距，内容相对外框多偏移约 6px。

## 终端输出录制、保存与事件日志（T29）

C# 出处：

- `ToggleTerminalOutputRecordingAsync`（`MainWindow.axaml.cs:6379-6455`）与
  `StartTerminalOutputRecording`/`StopTerminalOutputRecording`（6409-6475）：菜单项按
  是否正在录制切换文案；同一时刻只保留 `_recordingTerminal`，开始另一终端前先停止；
  `FileStream` 以 `FileMode.Create` 打开，输出经 `OutputReceived` 追加写盘。
- `SaveTerminalOutputAsync`（7162-7188）：建议名
  `{SafeFileName}-{yyyyMMdd-HHmmss}.txt`，经 `TerminalTranscript` 写完整回滚文本，
  成功后状态栏显示文件名。
- `ShowEventLogDialogAsync`（7246-7296）与 `ReadEventLogTail`（7298-7317）：客户区
  780×480，只读 TextBox（Consolas 12、边距 10,10,10,4），按钮「刷新」「关闭」
  88×30、间距 8、按钮行边距 0,0,10,10，读取 `run.log` 最后 200 行。
- `AppLog.Initialize/Write`（`AppLog.cs:19-87`）：`run.log` 超过 2 MiB 改名为
  `run.log.1`；每行带本地时间戳。

Rust 改动：

- 新增 `event_log.rs`：`init` 负责 2 MiB 轮转，`log` 追加
  `[yyyy-MM-dd HH:mm:ss] message`，`tail(200)` 跳过空行并返回尾部内容，文件缺失/
  为空时给中文占位；`safe_file_name` 与 `file_stamp` 供录制/保存建议名使用。
  Windows 时间戳调用 `GetLocalTime`，其他平台按 UTC 拆分民用日期。
- `tabs.rs`：`OutputRecord` 持有文件、路径与字节数；`start_output_record` 截断同名
  文件，`stop_output_record` 返回路径与字节数；`pump_rx` 汇总本轮送入终端仿真的
  字节后一次写盘，失败即停止录制并写日志；连接状态变化写事件日志；
  `transcript_for_save` 在非空文本末尾补 `\n`，空白尾行不写。
- `term_menu.rs`：录制项文案随 `recording_output` 切换，`has_tab` 决定启用；保存项
  按 `live` 启用；事件日志常启用。RTF 复制、打印继续置灰。
- `term_dialogs.rs`：`EventLogDialog` 在打开与刷新时读尾部 200 行；窗框内边距归零，
  内容按 C# 常数布置（文本区 426 高、按钮 88×30、间距 8、右/下边距 10）。
- `app.rs`：三项菜单动作、单终端录制、关闭标签停止录制、Windows 原生保存框、
  非 Windows 写配置目录、失败日志、键盘捕获与模态遮罩。`create_app` 在配置目录
  初始化 `run.log` 并写启动行。

实测（VM 会话 1，1038×730，构建 84,954,624 B，2026-12-07 01:14:54）：

- `shot-t29-menu.png`：菜单外框 232×616（x 705–936、y 114–729）；「录制终端输出到
  文件」文字中心 y=450、「保存到文件」y=480、「事件日志」y=708，均为黑色启用态；
  RTF 复制 y=191、打印 y=510 为灰色。
- `shot-t29-eventlog.png`：外框 780×504（x 129–908、y 113–616），文本区
  x 140–897（757 宽）、y 143–568（425 高）；刷新 88×30 位于 x 714–801，关闭
  88×30 位于 x 810–897，间距 9。
- 10 行日志均正常显示。旧格式的 U+300C/U+300D 在事件日志对话框中显示为方框，
  T29 改用 ASCII 方括号后正常。

未测与残余：录制与保存的落盘未通过截图驱动验证（原生保存框无法用现有脚本操作），
由单测覆盖；非 Windows 保存路径未在 VM 上运行；C# 录制原始输出字节，Rust 记录经
行尾仿真与关键字着色后的终端输入字节；保存成功不更新状态栏；`run.log` 行格式与
C# 不同但可同文件混排。RTF 复制、打印由 T31 接通。

## 特殊命令子菜单（T30）

C# 出处：

- `SpecialCommands`（`SpecialCommands.cs:1-64`）：`SpecialCommandDef` 含
  `Label`/`SshSignal`/`CtrlByte`/`IsBreak`；顶层 5 项 Break、SIGINT、SIGTERM、
  SIGKILL、SIGHUP；`More` 14 项为 RFC 4254 信号集的其余项，SIGTSTP 0x1A、
  SIGQUIT 0x1C 带控制字节。
- `IsAvailable`（`SpecialCommands.cs:57-64`）：SSH 要求 `SshSignal != null`；
  串口要求 `IsBreak || CtrlByte != null`；TCP/Telnet 只要求 `CtrlByte != null`；
  Local 全部不可用。
- `BuildSpecialCommandMenuItem`/`DispatchSpecialCommandAsync`
  （`MainWindow.axaml.cs:6985-7050`）：按会话类型构建子菜单并置灰；Break 在 SSH
  下发 break 请求，串口调用 `SendBreakAsync`，控制字节直接写终端输入；失败时
  `ShowErrorAsync`。

Rust 改动：

- `tabs.rs`：`SpecialCommand` 与 `SPECIAL_TOP`/`SPECIAL_MORE` 两张表，文案、信号名
  与控制字节逐项对齐 C#。`special_available` 实现可用性矩阵，`session_kind_name`
  供日志使用。`Tab::send_special` 按类型派发：SSH 调 `Conn::send_signal`；串口
  Break 调 `send_break`；串口/TCP/Telnet 的 `ctrl_byte` 写入 `tx`。
- `comtool-conn`：`Conn` 新增默认 `send_signal`/`send_break`，默认返回 `Err`。
  `SshConn` 新增 `Cmd::Signal(String)`，读循环执行
  `channel.signal(Sig::Custom(name))`；信号名原样发送，支持 OpenSSH 扩展信号。
  `SerialConn::send_break` 按 `set_break` → 250 ms → `clear_break` 顺序执行，
  等待期间不持锁。
- `term_menu.rs`：`State` 增加 `session_kind`，新增 `Action::SpecialCommand`；
  顶层 5 项后接「更多信号」14 项，按矩阵置灰。子菜单配置补调 `menu_style`：
  egui 子菜单默认样式会覆盖父菜单，未补时子项带 `#c2c2c2` 灰色按钮底。
- `term_dialogs.rs`：新增 `ErrorDialog`。`fixed_size(440×190)`，FA `f05e` 28px
  `#dc2626`，正文 12px 换行，「确定」96×30 贴右下；窗框 6px 内边距外补 10px，
  近似 C# Grid 的 16px 边距。
- `app.rs`：`dispatch_special_command` 写
  `[SpecialCmd] {label} (tab=…, kind=…) -> sent|unsupported/failed` 到 `run.log`，
  失败弹错误框；错误框纳入键盘捕获与模态遮罩。

实测（VM 会话 1，1038×730，构建 84,979,712 B，2026-12-07 02:45:06）：

- `shot-t30-special3.png`：SSH 会话。特殊命令子菜单 232×190（x 471–702、
  y 510–699），6 行中心 y 528/558/588/618/648/678；Break 灰色 `#7b7b7b`，
  其余 5 项黑色 `#1c1c1c`。
- `shot-t30-more3.png`：「更多信号」子菜单 232×430（x 705–936、y 268–697），
  14 行中心 y 286 起、行距 30。子菜单向左展开后，第三级向右展开并覆盖主菜单
  下半部；主菜单最末「事件日志」仍可见。
- `shot-t30-tcp2.png`：TCP 会话（连接被拒绝）。子菜单几何同 SSH，只有 SIGINT
  与「更多信号」启用；可用性只由会话类型决定。
- `shot-t30-error3.png`：未连接 TCP 标签点击 SIGINT 后的错误框，外框白色区域
  440×190（x 299–738、y 270–459），正文两行，按钮 96×30 位于
  (628,414)–(721,441)。`run.log` 记录 `-> unsupported/failed`。
- SSH 会话点击 SIGINT 后，`run.log` 记录
  `[SpecialCmd] SIGINT（中断） (tab=zlgmcu@172.16.66.48:22, kind=Ssh) -> sent`。

未测与残余：SSH Break 因 russh 0.65 无 RFC 4335 `break` 请求而置灰（C# 启用）；
错误框按钮无 C# 的绿色勾图标；串口 Break 与 TCP/Telnet 控制字节未接真实对端验证，
派发分支由 mock 单测覆盖；远端信号效果未做进程级观测。

## RTF 复制与打印（T31）

C# 出处：

- `TerminalRtf.BuildRtf`（`TerminalRtf.cs:17-198`）：按选区逐格取前景/背景色合并为
  同色 run；颜色表默认前景/背景占前两位、其余按出现顺序去重；输出纯 ASCII RTF，
  非 ASCII 写 `\uNNNN `，字号按 px×1.5 取半点值。
- `Win32RtfClipboard.SetRtfAndText`（`Win32RtfClipboard.cs:1-120`）：`OpenClipboard` →
  `EmptyClipboard` → `SetClipboardData(CF_RTF, ANSI)` + `SetClipboardData(CF_UNICODETEXT)`；
  不走 Avalonia 剪贴板，因为后者把 `CF_RTF` 按 UTF-16 写入会在首个 NUL 处截断。
- `TerminalPrint`（`TerminalPrint.cs:1-141`）：文本落临时 UTF-8 文件，起 PowerShell +
  WinForms `PrintDocument`/`PrintDialog`；`PrintTerminalAsync`
  （`MainWindow.axaml.cs:7317-7342`）选区优先，无选区取整屏转录。

Rust 改动：

- `term_rtf.rs`：`build_rtf` 逐行裁剪选区、合并同色 run、去重颜色表；转义 `\ { }`，
  非 ASCII 按 UTF-16 单元写 `\uNNNN `；字号 `(px × 1.5).round()`，下限 2。宽字符
  占位格跳过，空格保留以维持列对齐。
- `term_clipboard.rs`：`#[link]` 声明 `user32`/`kernel32`，`GlobalAlloc(GMEM_MOVEABLE)`
  写 `CF_RTF`(ANSI) 与 `CF_UNICODETEXT`(UTF-16LE)，剪贴板占用时重试 5 次；非 Windows
  返回 `false`，调用方退回 `Context::copy_text`。
- `term_print.rs`：`build_script` 与 C# 脚本逐行一致，路径单引号翻倍；Base64 编码
  UTF-16LE 脚本后经 `-EncodedCommand` 交给 `powershell.exe`；临时文件用完即删，
  CLIXML 噪声按 C# `TrimNoise` 过滤。
- `term_menu.rs`：新增 `Action::CopyRtf`/`Action::Print`；RTF 按 `has_selection` 启用，
  打印按 `live` 启用。`app.rs` 新增 `copy_rtf`/`print_terminal`/`poll_print`，打印在
  后台线程等待系统对话框，结果写 `run.log`。
- `selftest_rtf.rs`：`--selftest-rtf` 与生产同路径写入并回读 `CF_RTF`/
  `CF_UNICODETEXT`，结果写 `run.log`，退出码 0/2。

实测（VM 会话 1，1038×730，构建 85,079,040 B，2026-12-07 09:31:48）：

- `shot-t31-menu.png`：SSH 会话，拖拽选中多行后 Shift+右键。菜单外框 232×616，
  「复制带格式文本（RTF）」「打印」均为黑色启用态。
- `--selftest-rtf`：`run.log` 记录
  `[SelfTest] rtf: write=true rtf_len=72 rtf_match=true text_match=true`。
- GUI 点击 RTF 项后，`run.log` 记录 `已复制带格式文本（RTF）：624 字节`。

未测与残余：系统打印对话框未实际弹出（会阻塞 VM 会话且无打印机），仅验证脚本
生成、Base64 编码、Windows 编译与菜单启用态；RTF 不输出下划线/粗体（C# 同）；
选区空格保留使列对齐比 C# 更完整；打印成功/失败只写 `run.log`，C# 显示在状态栏。

## 扫描窗口对齐（T32）

C# 出处：

- `NetworkScanWindow.axaml`：表单 `Border` Padding 12,8；八位组框 32×24、Padding 0、
  文本居中；`ScanIpFieldsPanel` 左缩进 110、间距 4；标签 90 宽右对齐；Start scan
  与停止沿用 `SidebarActionButton`；表头 26 高、`#eeeeee` 底，9 列（120/160/60×7），
  列分隔线只在表头内；结果网格行用 FontAwesome。
- `PortScanWindow.axaml`：Grid 边距 12；IP 框 260 宽；单选组间距 14、范围框 64 宽、
  文本居中、`IsEnabled` 绑定 `RangeMode`；按钮行右对齐、间距 8、Padding 14,5；
  结果框 Border Padding 2、只读 TextBox；关闭按钮 Padding 18,5。
- `AppStyles.axaml:302-315`：`SidebarActionButton` accent 底、白字、圆角 3，
  `:disabled` Opacity 0.5。
- `NetworkScanWindowViewModel.cs`：单元格 `f00c` 绿、`f00d` 灰、`f141` 灰。

Rust 改动：

- `net_view.rs`：两个窗口的 `CentralPanel` 固定 12px 内边距，表单、输入框、表头、
  结果区与按钮改为在绝对坐标绘制；八位组框 `TextEdit` 设 `Margin::ZERO` 以容纳
  三位数字，端口 IP 框设 11px 左右内距。
- 新增 `action_button`：accent `#1e95f4` / 悬停 `#1a7fd4`、白字、圆角 3，
  11px FA 图标与 6px 间距；禁用底色 `#e6e6e6`、内容色 `#f2f2f2`。
- 表头分隔线只在 `band.top()+5..band.bottom()-6` 绘制；单元格按
  `table_x + 320.5 + 60×i` 定位；空结果显示空白，不再绘制占位文案。
- `field_style.rs` 的单选项改为选中时整圆 accent 蓝加 8px 白点、无描边，
  未选中仍白底 `#666666` 边；宏步骤编辑同时生效。

实测（VM 会话 1，构建 85,086,208 B，2026-12-07 10:26:12）：

- `shot-netfin2.png`（880×540）：分隔线 142/303/364/425/486/547/608/669，
  Start scan 476..572、停止 579..645、关闭 404..476（y=503..527）。
- `shot-portfin.png`（820×480）：IP 框 75..335、单选圆心 (34.5,80.5) 与
  (160.5,80.5)、范围框 265/374、Start scan 623..719、关闭 374..446（y=443..467）、
  结果首行 y=181。
- 与 C# 客户区参照逐项比较，结构元素偏差 ≤1px；差异集中在字形与抗锯齿。

未测与残余：网络扫描空状态未截图（验收钩子打开窗口即开始扫描），间距按 C#
带状态与空状态的 16px 高度差反推；字体光栅化差异见 UI 修复报告 §7 第 20 条。

## 移除会话确认框（T33）

C# 出处：

- `ConfirmDialog.axaml`：436 宽、`SizeToContent="Height"`、无系统装饰；外框 1px
  `TitleBarBorderBrush`；`Grid RowDefinitions="35,Auto,Auto"`，标题栏下沿 1px；
  标题 12px 左距 12、关闭按钮 35 宽、MDI `f05ad` 13px；内容 `Margin="16,14,16,0"`、
  `Spacing="6"`，问句 13px、名称/端点/备注 12px；按钮行 `Margin="16,16,16,14"`、
  `Spacing="8"`，两按钮 `Width="80"`，危险按钮 `Classes="DialogDanger"`。
- `SessionRemovalPrompt.cs`：标题 `Remove session`；问句
  `Remove this {kind} session?`；SSH/Telnet/TCP 取会话显示名与端点，串口用会话 id；
  名称与端点按 `StringComparison.Ordinal` 相同则省略端点；SSH/Telnet 且
  `PasswordCache` 有值时备注 `The saved password will also be deleted.`。
- `MainWindow.axaml.cs:940-976`：确认后按类型移除会话，SSH/Telnet 同时清密码缓存。

Rust 改动：

- 新增 `confirm.rs`：`RemoveConfirm` 增加 title/name/note，`remove_prompt` 复用
  `ssh_display_name`/`ssh_detail`/`telnet_*`/`tcp_*` 组装文案；`ComtoolApp` 新增
  `pw_cache`，在带密码的 SSH/Telnet 连接成功后写入，移除会话时清除。
- 绘制由 `egui::Window` 改为 `egui::Area`：436 宽、高度按内容计算；自绘 1px 外框、
  35px 标题栏（12px 标题、35×34 关闭叉、悬停 `#e5e5e5`）、问句/名称/端点/备注四段、
  80×28 按钮（Cancel `#cccccc`、Remove `#c42b1c` 白字、圆角 3）；Enter/Esc 取消。
- 高度按 C# 截图整数行盒计算：无备注 172（1+34+1+14+18+6+16+6+16+16+28+14+1+1），
  带备注 194；背景层用透明 `Modal` 阻断主窗口交互。

实测（VM 会话 1，构建 85,112,832 B，2026-12-07 10:56:43）：

- `shot-t33-confirm.png`：外框 436×172，标题 y=13..22 x=14..420、问句 y=54..63
  x=18..176、名称 y=78..86 x=18..87，与 C# 参照相同；整图平均绝对差 2.97/255。
- `shot-t33-confirm-note.png`：外框 436×194，备注行 y=121..129、按钮行下移。
- 客户区点击关闭叉 (620,182)、Cancel (498,306)、Remove (586,306) 均关闭对话框；
  点击 Remove 后远端临时 config 的 `sshSessions` 为空。

未测与残余：备注行无 C# 对照截图；按钮填充边缘存在 ≤1px 抗锯齿差异；悬停色与
深色主题未逐像素比对；标题栏拖动未实现，见 UI 修复报告 §7 第 21 条。

## SSH 密码框（T34）

C# 出处：

- `SshPasswordDialog.cs`：独立 `Window`，`Width=390`、`Height=190`、
  `MinWidth=320`、`MinHeight=170`、`CanResize=False`、`WindowStartupLocation=CenterOwner`；
  内容外边距 16；标题 `SSH password` 14px SemiBold；密码框 358×32、圆角 4，
  聚焦 2px `#0078d7`、失焦 1px `#666666`，左右内距 9，占位 `Password`，
  `PasswordChar='\u25cf'`；`Remember password` 复选框 20×20、默认勾选、文字 14px
  自 x=44 起；Cancel/OK 各 80×28、间距 8、右对齐，按钮行 y=128。
- `MainWindow.axaml.cs`：连接成功后才调用 `RememberSshPassword`，未勾选时仅写入
  进程内密码缓存，勾选时同时加密写回配置。

Rust 改动：

- 新增 `ssh_password.rs`：`egui::Viewport` 复刻独立窗口（标题 `SSH password`、
  390×190、不可缩放、首帧按父窗居中）；删除原 `egui::Window("SSH 密码")` 与
  `SshPrompt`，改由 `SshPasswordPrompt` 持有会话、密码缓冲与 Remember。
- 新增 `PasswordBuffer: TextBuffer`：界面显示 U+25CF「●」，内部保留明文，
  撤销/重做按掩码快照还原明文；不使用 egui 内置 `.password(true)`（其掩码为
  U+2022「•」）。
- `fonts.rs` 在 Windows 注册 `Segoe UI Symbol`。密码框有内容时改用该字族并设置
  自定义 layouter：补 0.8px 字距、行盒压到 17px，使掩码步进约 12.8px，与 C# 的
  28/41/54/67/80/92 起点一致。
- 焦点与键盘：首帧聚焦密码框；Enter 提交、Esc 与关闭请求取消；点击 Remember
  行切换勾选；密码为空时提交不关闭窗口。提交后经
  `open_ssh_session_with_password` → `open_ssh_conn_inner(s, Some((password,
  remember)))` 建立连接，连接成功才写 `pw_cache`，勾选 Remember 时写回 `passwd_enc`
  并保存配置。
- `deploy/interactive-shot.ps1` 新增 `-Paste`，配合
  `COMTOOL_RS_DEMO_SSH_PASSWORD=<会话 key 或 host>` 采集输入态。

实测（VM 会话 1，构建 85,157,376 B，2026-12-07 11:43:17）：

- `shot-t34-sshpw-empty2.png`（390×190）：标题墨迹 (17..287, 20..33) 对 C#
  (17..277, 19..32)；占位文字 (29..87, 55..65) 对 C# (28..89, 56..65)；
  复选框蓝区 (16..35, 93..112) 色值 `#0078d7`；Remember 文字 (45..183, 99..112)
  对 C# (45..182, 99..111)；Cancel/OK 填充 x=206..373、y=128..155 对 C#
  207..372、128..155。
- `shot-t34-sshpw-typed.png`（390×190）：6 个 `●` 起点 28/41/54/66/79/92、
  宽 10px，C# 28/41/54/67/80/92；光标 x=103、y=51..70，C# x=102、y=52..68；
  聚焦边框两行 `#0078d7`，与 C# 相同。

未测与残余：标题块因 Rust 用 `Microsoft YaHei UI Bold` 对应 C# SemiBold，墨迹
右缘多 10px（287 对 277）；C# 为 ClearType、Rust 为灰度抗锯齿；掩码基线比 C# 低
1px；egui `cursor_rect` 上下各扩 1.5px，光标高 20px 对 C# 17px；按钮填充存在
0.5px 相位差；本轮只采集空态与输入态截图，Remember 切换、Cancel/OK 点击、
Enter/Esc 与连接成功后的写盘路径由代码审查确认，未在 VM 上逐项点击验证。
深色主题与悬停态未截图比对，见 UI 修复报告 §7 第 22 条。

## SSH 登录框与空密码（T35）

C# 出处：`SshPasswordDialog.cs` 只要求密码非空（`Submit()` 在 `Password.Length > 0`
时才关闭），没有用户名补录形态；`MainWindow.axaml.cs:1310-1380` 在无密钥且无缓存
密码时弹密码框，认证失败最多重试两次。

Rust 改动：

- `SshPasswordPrompt` 增加 `needs_username`/`username`/`pending_dialog`。会话用户名
  为空时标题改为 `SSH login`、客户区 390×230；标题下先放 Username 输入框
  （358×32、占位 `Username`），密码框、Remember 复选框与按钮行整体下移 40px。
  OK 在用户名为空时置灰（`#e6e6e6` 底、`#a0a0a0` 字、不响应点击与 Enter）。
- 两个入口都生效：侧栏点击空用户名会话、或新建连接对话框 SSH 页空用户名点
  Connect，都打开登录框；后者把表单存入 `pending_dialog`，已填密码带入登录框，
  补录后按原 host/port/alias/keyfile 保存会话再连接。
- 补录用户名经 `rewrite_ssh_session_key` 写回配置：旧 `@host:port` 更新为新
  `user@host:port` 与 user，已开 tab 的 `session_id` 与 `pw_cache` 同步迁移；
  新 key 已存在时删除空用户名占位项，不产生重复 key。
- 空密码：`open_ssh_conn_inner` 先把本次输入写入连接用会话副本（空输入清空副本
  的 `passwd_enc`），`connect_authenticated` 在密码为空时先调用
  `authenticate_none`，失败再试私钥。空密码不写 `passwd_enc`、不进 `pw_cache`。
- 修复 T34 遗留：此前输入密码只用于写盘，连接仍读配置中的密码；现连接与写盘
  都以输入值为准。
- 截图钩子 `COMTOOL_RS_DEMO_SSH_LOGIN=<host[:port]>`：首帧打开登录形态，不连接、
  不落盘。

实测（VM 会话 1，构建 85,183,488 B，2026-12-07 11:55:00）：

- `shot-t35-login-empty.png`（390×230）：标题墨迹 (17..194, 20..33)，Username 占位
  (29..93, 55..65)，Password 占位 (28..88, 95..105)，Remember 文字 (45..183,
  139..152)，Cancel/OK 文字 y=176..186；用户名框聚焦蓝边 y=45..46、75..76，
  密码框灰边 y=85、116，按钮填充 y=168..195，OK 底色 `#e6e6e6`。
- `shot-t35-login-typed.png`（390×230）：Username 为 `alice`，墨迹 (28..57,
  51..70)，OK 恢复 `#cccccc` 底、黑字。
- `shot-t35-sshpw-empty.png`（390×190）：与 T34 空态整图差异仅在光标闪烁相位
  （x=27、y=51..71），密码形态未回归。

未测与残余：C# 无登录形态，390×230 与置灰配色为 Rust 扩展，未做 C# 像素对照；
`authenticate_none` 的成功路径未用接受 none 认证的服务端实测；两个入口补录后的
真实连接未在 VM 上完成端到端验证；登录框 Cancel 不返回 SSH 设置窗，表单随之
丢弃。见 UI 修复报告 §7 第 23 条。

## SFTP 远程监控开关（T36）

C# 出处：`SftpPane.axaml:47-83` 的 `ToggleButton.MonitorToggle` 样式与
`559-598` 的 `MonitorBar`。该条位于 SFTP 面板第 7 行，`Border` 无外边距、
只有 1px 上边框，`ToggleButton` 拉伸填满整行，内容用 `StackPanel` 居中：
FontAwesome `\u{e163}` 11px + 4px 间距 + 11px「远程监控」。未选中前景
`#666666`、悬停 `#e7e7e7`/`#3d3d3d`、选中 `#e8f5ee`/`#0f8a63` SemiBold、
选中悬停 `#dcf0e5`/`#0b7454`。

Rust 改动：

- `sftp_footer` 面板改为 `Frame::NONE` 并关闭分隔线，去掉 egui
  `side_top_panel` 默认的 8,2 内边距和 1px 分隔线；此前监控条位于
  x=48..451、y=694..717。
- `draw_footer` 末行改为自绘 24px 通栏：底色 `#f1f1f1`（选中 `#e8f5ee`）、
  上边框 `#d4d4d4`；悬停 `#e7e7e7`、选中悬停 `#dcf0e5`、选中按下
  `#d0e9dc`；前景 `#666666`/`#3d3d3d`/`#0f8a63`/`#0b7454`。图标与文字
  均 11px、间距 4px，按整条中心水平居中；选中时文字使用
  `Microsoft YaHei UI Bold` 对应 C# SemiBold。`SftpAct::SetMonitor` 的
  切换行为不变，悬停提示仍为「远程监控」。

实测（VM 会话 1，构建 85,201,408 B，2026-12-07 12:35:51）：

- `shot-t36-sftp-off.png`（1038×730）：上边框 y=696 `#d4d4d4`，填充
  y=697..719 `#f1f1f1`，横跨 x=40..459；图标与文字墨迹 (220..279,
  703..712)。
- `shot-t36-sftp-on.png`（1038×730）：填充 `#e8f5ee`，文字 `#0f8a63`，
  墨迹 (220..279, 703..713)。
- C# 参照 `cs-ref-monitor-off.png`、`cs-ref-monitor-on2.png`（均 1038×730）：
  上边框 y=696、填充 y=697..719、横跨 x=40..457，墨迹 (220..280, 703..713)。
  Rust 的 y 范围、边框与两套底色和 C# 相同；右缘比 C# 多 2px，来自 SFTP
  面板宽度（侧栏 40px 图标轨 + 420px 面板，取整差），不是监控条自身布局；
  文字墨迹左缘与 C# 相同，右缘少 1px，为 Bold 对 SemiBold 的字宽差。
- 悬停与按下态按 C# `MonitorToggle` 样式实现，按「截图无悬停态、无工具
  提示」的要求未采集。C# 该条使用字面色值、无深色覆盖，Rust 同样固定为
  这组颜色；T37 的深色取值见 `theme.rs` 的 `mon_*` 断言。

## 状态栏监控分段（T37）

C# 出处：`MainWindow.axaml:27-58` 的 `Border.MonSeg` 样式、
`456-541` 的分段模板（含 56×18 CPU 条与 28 列 × 2px）、
`MainViewModel.Monitor.cs:359-460` 的分段文本与可见性、`186-200` 的
`CpuBarColor`、`ThemeLight.axaml:55-70` 与 `ThemeDark.axaml:44-56` 的
`MonSeg*` / `Mon*IconBrush` / `MonCpuBarTrackBrush`。

Rust 改动：

- `theme.rs` 新增 `mon_seg_text`、`mon_icon`、`mon_icon_dark`、
  `mon_cpu_icon`、`mon_ram_icon`、`mon_net_up_icon`、`mon_net_down_icon`、
  `mon_icon_disk`、`mon_icon_uptime`、`mon_cpu_track`，浅色与深色分别按
  C# 资源取值；`mon_seg_border` 由 `#d0d0d0` 改为 `#b4b4b4`，
  `mon_seg_hot` 浅色 `#ff6400`、深色 `#ff8a3d`。主题断言同步补充。
- `monitor_ui.rs` 的 `seg_frame` 改为圆角 2、内边距 7,3、外边距 0,1；
  新增 `seg_box`/`seg_line`/`seg_icon`/`seg_text`，13px 文本的行盒固定为
  18px（`TextFormat.line_height`），使盒子总高为 26px。此前 epaint 的
  13px 默认行高为 20px，盒子高 28px（截图 y=691..718）。
- 新增 C# 文本格式 `seg_cpu_text`（`{n}%`）、`seg_ram_text`
  （`x.xx GB / y.xx GB`）、`seg_net_text`（`x.xx Mb/s`）、
  `seg_partition_text`（`{mount}: {pct}%`）。`draw_segments` 改为
  图标 + 文本 + 56×18 CPU 迷你条，分组 `Spacing=3`、左 4、右 8；
  CPU 条轨道 `#1f1f1f`（深色 `#111111`）、圆角 2、28 列 × 2px，
  按轨道裁剪，列色沿用 `CpuBarColor`（≥80 `#d84a2f`、≥50 `#e8a31a`、
  其余 `#2e9e4f`）；分区段只在首个盒子画磁盘图标，占用率 ≥80% 用
  `mon_seg_hot`。
- `app.rs` 的状态栏 `Panel::bottom("comtool_status_bar")` 关闭
  `show_separator_line`，顶边不再画 `#b4b4b4` 分隔线；无快照时中间列
  补 4px 左边距对应 C# `Margin="4,0,4,0"`。
- 新增单测 `seg_box_height_matches_csharp`（1px 边框 + 3px 内边距 +
  18px 内容 + 3px + 1px = 26px，加外边距后 28px）与
  `segment_texts_match_csharp_view_model`（CPU/RAM/网络/分区文本格式）。

实测（VM 会话 1，构建 85,201,408 B，2026-12-07 12:35:51）：

- `shot-t37-monitor-off.png`（1038×730）：y=686 起为 `#f0f0f0`，顶边无
  `#b4b4b4` 分隔线；监控关闭时不显示分段。
- `shot-t37-monitor-on.png`（1038×730）：分段盒 y=690..715（26px），内容
  行高 18px；自左至右 host 467..562、CPU 568..681、RAM 685..834、上传
  840..933、下载 939..1027（右缘被状态栏边界裁剪）。
- C# 参照 `cs-ref-monitor-on2.png`：分段盒同为 y=690..715；host 467..562、
  CPU 568..682、RAM 686..838、上传 842..938、下载 942..1036。Rust 各盒
  比 C# 窄 1–3px，累计左移不超过 3px。墨迹对照（Rust 对 C#）：
  host (475..555, 696..710) 对 (475..555, 697..710)，CPU
  (577..673, 694..711) 对 (577..674, 694..711)，RAM (693..826, 698..709)
  对 (695..828, 698..709)，上传 (848..927, 697..709) 对 (850..929,
  697..709)，下载 (947..1026, 697..709) 对 (950..1029, 697..709)。
  差异来自灰度抗锯齿相对 C# ClearType 的字形步进，配色与盒子高度一致。
- CPU 迷你条：Rust (618..673, 694..711)，C# (619..674, 694..711)，均
  56×18；轨道 `#1f1f1f`，列色 `#2e9e4f`/`#e8a31a`/`#d84a2f` 与
  C# `CpuBarColor` 相同。
- 1038px 窗口宽度下，C# 与 Rust 都只显示 host、CPU、RAM、上传、下载五段。
  为区分「字段缺失」与「宽度裁切」，另把窗口加宽到 1700px 复采一轮：
  C# `cs-ref-monitor-wide.png`（1700×800，98,889 B，SHA-256
  `0c9386d7…`）与 Rust `shot-t37-wide.png`（1700×730，163,363 B，
  `18ef44e4…`）都在下载段之后继续显示正常运行时间与 `/`、`/boot/efi`、
  `/media/sangfor/vdb` 三个分区段，其中 90% 的分区段为热色；因此 1038px
  下的缺段来自宽度裁切，不是字段缺失。该轮只用于确认字段存在，监控数值
  随采样时刻变化，不计入交付截图。
- C# 的下载盒边框溢出 BodyGrid 的 10px 右边距到 x=1036，Rust 在状态栏
  边界 x=1027 裁剪，因而末盒右侧边框与 8px 内边距不可见，文字完整。该
  差异不影响前四段与文字内容，见 UI 修复报告 §7 第 25 条。
- 深色主题配色按 C# 资源实现并有断言，未采集截图。

## 滚动条按住连续翻页（T38）

C# 出处：`TerminalSmoothPager.cs:35-42` 的 `HoldDelayMs=350`、`StepIntervalMs=16`、
`LinesPerStep=1`，`90-143` 的 `Press`/`Advance`/`Release`，`180-244` 的指针接管。
按下轨道空白区（`PART_PageUp/DownButton`）立即翻一屏；按住满 350ms 后每 16ms
滚 1 行，松开、指针捕获丢失或终端离开可视树即停。滑块拖动与上下箭头保持原行为。

Rust 改动：

- `term_view.rs` 新增 `ScrollHold`（350/16/1 三个常量，`press`/`advance`/`release`
  按 C# 的跨帧累计方式返回应滚行数）、`ScrollZone`（箭头/轨道上/轨道下/滑块）
  与 `ScrollState`（按住与拖动互斥）。
- `draw_scrollbar` 在轨道空白区按下时立即翻一屏并按按下方向进入按住状态；
  按住期间请求重绘，满 350ms 后逐行滚动；松开、窗口失焦或滚动条隐藏时清零。
  按下帧不把空闲帧间隔算入按住时长，与 C# `Press` 之后才起第一拍的定时器一致。
- 只有按下起点在滑块内才进入拖动，避免按住翻页时误触拖动；轨道松开时不再
  重复翻页，上下箭头保持单击滚一行。
- 状态存放在 egui 临时数据中，按 tab 区分，不修改 `Tab` 结构与配置。
- `deploy/interactive-shot.ps1` 增加 `-Hold`、`-Enter` 与 `-PreDelay`，`run-shot2.py`
  透传对应参数，用于合成「按住轨道」的手势截图。

实测（VM 会话 1，构建 85,208,064 B，2026-12-07 14:12:11）：

- 以 SSH 会话执行 `seq 1 300`，终端保留 300 行输出；滚动条位于 x=1012..1027，
  在客户区 (1019,200) 的轨道空白区按下。
- `shot-t38-page2.png`（1038×730，123,914 B，SHA-256 `e934178d…`）：按住 80ms
  即松开，只翻一屏，顶端行号由 260 变为 218（42 行）。
- `shot-t38-hold2.png`（1038×730，124,139 B，SHA-256 `80d48a3a…`）：按住
  1200ms，顶端行号 163，比单击多 55 行；按 350ms 延迟加 850ms/16ms 估算
  为 53 行，多出的 2 行未逐帧核对（行数按帧间隔累计）。截图为松开约 2.4s
  后所摄，若仍持续滚动应已推进约 150 行到顶部附近，实测停在 163，可确认
  松开后已停止。
- 两张截图均在松开后把指针移到 (5,5)，无悬停态与工具提示。

未截图与残余：

- C# 侧只以源码核对 350/16/1 的节奏，未在 C# 临时实例上合成按住手势截图。
- 连续滚动按帧推进，实际速率受 VM 帧率与松开事件的到达时刻影响（本次
  1200ms 多 55 行）；未在 30/60/144Hz 下逐档测量。
- 按下后窗口失焦、滚动条隐藏与标签切换的清零路径由状态逻辑覆盖，未逐项点击。

## 错误框按钮图标与居中（T39）

C# 出处：`MainWindow.axaml.cs:3399-3420` 的 `ShowErrorAsync` 使用
`DialogButtonContent("确定", "\uf00c", "#16a34a")`，按钮 96×30；`5112-5137`
的 `DialogButtonContent` 为水平 StackPanel，`Spacing=6` 且居中，Font Awesome
勾 12px、显式色 `#16a34a`，文字 12px 继承按钮前景；`5140-5157` 的
`BottomButtonRow` 把按钮行置于内容区底部并水平居中。

Rust 改动：

- `term_dialogs.rs` 新增 `error_ok_label()`：两段 `LayoutJob`，FA `\u{f00c}`
  12px `#16a34a`，第二段以 6px `leading_space` 接 12px「确定」；文字色用
  `Color32::PLACEHOLDER`，由按钮前景解析。
- 错误框按钮改用该 job，尺寸仍为 96×30；按钮行由右对齐改为
  `Layout::bottom_up(Align::Center)`，贴内容区底边并水平居中，与 C#
  `BottomButtonRow` 一致。
- `deploy/interactive-shot.ps1` 增加 `-NoIme`，截图前解除 IME 关联，避免
  候选窗与组合文本进入验收截图；`run-shot2.py` 透传该参数。

单测：`error_ok_button_matches_csharp_dialog_button_content` 校验两段文本、
字族、12px 字号、勾色、6px 间距与文字占位色；
`error_ok_button_content_fits_csharp_button` 在安装字体后断言内容宽 ≤88px、
高 ≤26px。

实测（VM 会话 1，构建 85,209,600 B，2026-12-07 15:26:46）：

- C# 参照 `cs-ref-error-menu.png`（1038×730，23,217 B，SHA-256 `c6179110…`）：
  临时实例以同一配置打开未连接的 TCP 会话，`ShowErrorAsync` 弹出「连接失败」
  错误框；按钮可见范围 x=472..565、y=426..453，绿勾 x=500..508、y=436..442，
  「确定」墨迹 x=517..538。
- `shot-t39-error5.png`（1038×730，43,530 B，SHA-256 `74c67ed5…`）：同一路径
  （未连接 TCP → Shift+右键 → 特殊命令 → SIGINT）弹出错误框；按钮可见范围
  x=472..565、y=414..441，绿勾 x=499..508、y=426..432，「确定」墨迹
  x=516..538。按钮左右边界与 C# 相同，内容横向墨迹差 ≤1px；纵向差 12px
  来自外框高度，见下条。
- 截图前指针移到 (5,5)，无悬停态与工具提示；`-NoIme` 在截图日志中记录
  `ime detached`。

未截图与残余：

- Rust 按 `fixed_size(440,190)` 绘制，实测外框 442×190（含 egui 标题栏）；
  C# `CreateDialog(440,190)` 的客户区为 190，实测外框 442×222（加 32px
  系统标题栏）。两者均垂直居中，按钮相对外框底边各为 18px，绝对 y 差 12px。
  外框高度语义差异沿用 T30 记录；外框高度已由 T40 修正，见下节。
- 深色主题下按钮前景与绿勾未单独截图。

## 错误框外框高度（T40）

C# 出处：`MainWindow.axaml.cs:3399-3401` 的 `ShowErrorAsync` 调用
`CreateDialog(440, 190)`；`5162-5175` 的 `CreateDialog` 把 `Width`/`Height`
直接赋给 `Window`，即客户区 440×190。Windows 系统标题栏高 32px，C# 实测外框
442×222（含 1px 边框）。T39 的 Rust 外框为 442×190，按钮绝对 y 比 C# 高 12px。

Rust 改动：

- `term_dialogs.rs` 新增 `ERROR_DIALOG_CLIENT`（440×190）、
  `ERROR_DIALOG_TITLE_H`（32）与 `ERROR_DIALOG_SIZE`（440×222）；错误框窗口
  改用 `fixed_size(ERROR_DIALOG_SIZE)`，把 C# 的客户区高度加回系统标题栏。
- egui 的 `fixed_size` 只限制可用区域，不可缩放窗口仍按内容高度收缩；
  新增 `error_dialog_content_size()`，在设置 408×120 最小内容区后再
  `set_min_height(ui.available_height().max(120.0))`，把内容撑到 190，外框
  稳定在 222。正文、图标与按钮的相对布局未改动。
- `deploy/interactive-shot.ps1` 增加 `-Exe`，用于部署 exe 被运行实例占用时
  以新构建的副本截图；`run-shot2.py` 透传该参数。

单测：`error_dialog_frame_matches_csharp` 断言三个尺寸常量，并在无头
`egui::Context` 中连续运行三帧，断言窗口矩形为 440×222。

实测（VM 会话 1，构建 36,382,208 B，2026-12-07 16:29:58）：

- C# 参照 `cs-ref-error-menu.png`（1038×730）：错误框外框 x=298..739、
  y=250..471，即 442×222；「确定」按钮填充 x=474..563、y=425..454，
  相对外框顶边 175px、底边 17px。
- `shot-t40-error5.png`（1038×730，43,591 B，SHA-256
  `e852afa8ad4ab2ab837dd098c95478577eb6e549a4541069a3544f36c329d7cf`）：
  C# 同一路径（未连接 TCP → Shift+右键 → 特殊命令 → SIGINT）弹出错误框；
  外框 x=298..739、y=254..475，即 442×222；按钮填充 x=473..564、
  y=429..458，相对外框顶边 175px、底边 17px，与 C# 相同。外框绝对 y 比
  C# 低 4px；外框内相对位置不受影响，居中基准未调整。
- 截图前指针移到 (5,5)，日志记录 `ime detached`，无悬停态、工具提示或
  遮挡窗口。

未截图与残余：

- 深色主题下错误框外框与按钮的配色未单独复核。
- 对话框绝对位置的 4px 差异未消除；本次范围是外框高度与内部相对布局。

## 终端中英混排基线与配色（T41）

现象：同一行同时含中文与拉丁字符时，拉丁字形比中文高约半个字头；终端文字
观感发虚。

原因：

- `term_view.rs` 逐字调用 `painter.text(..., Align2::LEFT_TOP, ...)`，每个字形按
  自身 face 的 ascent 决定基线。Consolas 14.5px 的 ascent 为 10.77px（epaint 行
  基线取整 11px），Microsoft YaHei UI 为 14.73px（取整 15px），CJK 基线因此比
  拉丁低 4px。CPU 光栅（`draw.rs`）与 C# 均以主字体基线为基准，再叠加 CJK `dy`
  做单元格内居中，UI 路径未套用该模型。
- Rust 终端沿用 xterm 默认配色（前景 `#cccccc`、背景 `#000000`），C# 为
  `TerminalTheme` 的 `#ececec` / `#1c1c1c`；同一探针截图内 Rust 字形最高亮度
  204，C# 为 236。C# 另使用 RGB 子像素抗锯齿，epaint 0.37 只有灰度抗锯齿。

改动：

- `term_view.rs`：新增 `glyph_origin_y()`，按
  `row_top + baseline_px + dy − galley 基线` 计算绘制原点；逐字先
  `layout_no_wrap` 取该 face 的 `Glyph::pos.y`，再 `painter.galley` 落字。拉丁与
  CJK 共用主字体基线，CJK 仅保留 `CjkOffset` 的居中偏移。
- `term.rs`：`ANSI16`、默认前景/背景/光标改为 C# `TerminalTheme` 常量
  （`#1c1c1c` / `#ececec` / `#b4b4c0`；基础 16 色取 MobaXterm，品红为用户 ini
  覆盖值 `#ff4dff` / `#ff7dff`）；`draw.rs` 与 `term_view.rs` 的 1px 光标描边
  同步改为 `#b4b4c0`。
- 单测：`palette_matches_mobaxterm_theme` 断言主题色与基础 16 色；
  `glyph_origin_uses_shared_baseline_across_faces` 断言两种 face 的基线均为
  `row_top + baseline_px + dy`。

实测（VM 会话 1，构建 36,380,160 B，2026-12-07 17:12:01）：

- `shot-t41-term3.png`（1038×730，47,518 B，SHA-256
  `9f6f974a4512842d59039feff0215999fe112d73a7b6ad8be7683c39f72f35c1`）：
  同一行 `CJKALIGN校验abcABCxyz 测试`，拉丁升部顶 y=188、基线 y=197；CJK ink
  y=187..199，即顶差 −1px、底差 +2px。C# `--selftest-r72` 同字号参照为顶差
  −1、底差 +3（`r72-run.log`），两项差 0–1px。
- 混排行 `扩展安全维护（ESM）Infrastructure 未启用。`：拉丁 `ESM` y=101..110，
  CJK y=100..112/113，与上一行同向对齐，不再出现 CJK 低半个字头。
- 终端背景实测 `#1c1c1c`，字形前景 `#ececec`（236），与 C# 主题一致；改动前
  同一区域为 `#000000` / `#cccccc`（204）。

未完成：

- 行高仍为 14.5px（C# 16.978px，含 lineGap）。本次只改基线与配色，未重排网格，
  见 §7 第 3 条。
- RGB 子像素抗锯齿不可用：epaint 0.37 无 LCD 子像素路径，替换或补丁光栅器需
  新增依赖，超出“不新增依赖”约束。灰度 AA 下边缘仍与 C# 不完全相同。

## 连接设置独立窗口（T42）

现象：用户报告「连接设置」窗口与 C# 不一致，且不能移动。

原因：

- 对话框此前用 egui 内嵌 `Window` 并 `anchor(CENTER_CENTER)` 绘制。内嵌窗口没有
  系统标题栏，无法用指针拖动；高度还受主视口内容区截断（850×500 视口下客户区
  仅 378×445，C# 为 380×500）。
- 串口面板沿用 egui 默认 ComboBox/TextEdit，行高、边框与箭头与 C# Fluent 不同；
  `grid_row` 的标签列按文字宽度收缩，字段列落在 x≈58–92 而非 x=134。

改动：

- 改为 `ctx.show_viewport_immediate` 独立系统窗口（与 `ssh_password.rs` 同模式）：
  客户区 380×500、最小 360×440、可缩放、`with_taskbar(false)`，首帧相对主窗口
  居中，标题 `${session} - Connection settings`（编辑时取会话名或别名，新建为
  `terminal`；新增 `dialog_title`）；Close 按钮与 `close_requested` 均关闭
  视口，系统标题栏负责拖动与缩放。
- 新增 `group_box`（边框 `#666666`、圆角 4、标题 16px 压顶边、底边留 14px）、
  `grid_row`（标签列精确 100px 加 8px 项间距，字段列从 x=134 起，文字自绘左对齐）、
  `combo_box`（白底、1px `#666666`、2px 圆角、文字左内边距 13px、右侧 12×6 折线，
  并按 C# ContentPresenter 右边界裁剪，宽 67 的 Parity 与 C# 一样显示 `Non`）与
  `editable_combo`（顶部 24px 编辑区，Baudrate 可直接输入）。
- `checkbox_row` 由 18×18 修正为 20×20（圆角 3、文字左缘距框 9px）。C# Fluent
  复选框实际为 20×20，T21/T22 记为 18×18 是测量误差；新尺寸与连接对话框 C#
  坐标一致，重配置对话框复采后无重叠。
- OPEN 与 Close：egui 按钮最小高度取 `spacing.interact_size.y`，绘制前临时收为
  30，得到 C# 的 OPEN 328×30、Close 100×30；底色 `#0f88eb`、圆角 4、无边框。
- 浅色皮肤正文 `#000000`、占位 `#b3b3b3`；深色沿用主题文字色。
- SSH 页 Key file 行补 C# `KeyFileBrowseButton`：文本框 121、间距 4、30×28
  按钮（FA `f141`「…」，悬停提示 `Browse for SSH key file`），点击调用
  `rfd::FileDialog` 选择文件并回填；非 Windows 平台不弹框。
- 各页单行文本框改为 C# 的 28px 高且文字垂直居中（新增 `add_conn_text`）：
  C# `TextBox Height="28"`，而 Fluent `ComboBox` 最小高为 32；egui 的
  `TextEdit` 最小高度同样取 `spacing.interact_size.y`（下拉框为 32），原实现把
  28 撑到 32，文字贴顶、行距 38。现在放置期间临时收为 28 并
  `align(Align2::LEFT_CENTER)`，SSH/Telnet/TCP 文本行回到 28、行距 34，
  SSH 页 Port 的 `22` 墨迹中心与字段中心重合。
- `deploy/interactive-shot.ps1` 的 `-Drag` 增加拖动前后窗口矩形日志。

实测（VM 会话 2，构建 36,360,704 B，2026-12-07 20:04:28）：

- `shot-t42i.png`（380×500，15,503 B，SHA-256
  `65734c0ae50e11972f2f68ea52a63fb6835fa2258575d082adc86387841c1527`）与 C#
  参照 `cs-ref-r50-dialog.png` 逐像素对照：GroupBox 边框 x=12..367、
  y=22..389（1px `#666666`，圆角处抗锯齿）；字段框 x=134、宽 155/67、行距 38；
  复选框 20×20（x26..45、x88..107，y314..333）；OPEN 填充 x26..353、
  y346..375；Close 填充 x268..367、y458..487；「Connection」起笔 x=22。
  以上坐标与 C# 相同。整图绝对差大于 40 的像素 3,546 个（1.87%），集中在
  字形边缘与箭头折线。
- 文本：Baudrate 文字墨迹 (147,126)–(278,136)、占位 `No serial ports`
  (147,91)–(278,101)；Rust 占位起笔 x=148、墨迹底边 y=100，与 C# 差 1px。
- SSH 页 `shot-t42i-ssh.png`（380×500，13,025 B）：Host 文本框 y=80..107、
  Port y=114..141，行距 34，与 C# `Height=28` + `RowSpacing=6` 一致；Port 的
  `22` 墨迹 (143,124)–(154,132)，中心 y=128，字段中心 127.5。Key file 文本框
  x=134..254（121）、按钮 x=259..288（30）、间距 4，与 C# 的
  `155 = 121 + 4 + 30` 相同。
- 可移动性：从系统标题栏 (190,−20) 拖到 (250,20)，窗口矩形由 L=770,T=275
  变为 L=830,T=315（+60,+40）；拖动后客户区截图 `shot-t42i-drag.png` 与
  静止截图 SHA-256 相同，内容未变。

残余差异：正文为灰度抗锯齿，C# 为 RGB 子像素抗锯齿，字形亮度与步进不同
（`115200` 墨迹宽 41 对 39）；「Connection」顶端高 1px（y15 对 y16）；折线箭头
经 1px 线宽抗锯齿后墨迹 13×8 对 12×6。

## 串口写入线程化（T43）

现象：用户报告串口会话按回车后界面无反应，程序进入「未响应」；同一会话中
拖动窗口出现黑边、拖不到目标位置且卡顿。

原因：

- `SerialConn::tx` 在 egui 帧循环（UI 线程）内取端口锁后同步 `write_all`，
  读线程每次读数据也持同一把锁。设备不取数据（流控、USB 驱动缓冲满、固件
  停摆）时 `WriteFile` 可能长时间不返回，UI 线程被阻塞，帧循环停摆，Windows
  将该窗口判为「未响应」。
- 窗口拖动、贴靠与缩放期间 DWM 需要新帧。UI 线程停摆时窗口只能保留旧帧，
  新暴露或新扩大的区域显示 eframe 清屏色（浅色主题下为 (8,8,8)），即用户看到
  的「黑边」；拖动也因消息泵停摆无法按预期完成。
- `close()` 旧实现同样无限等待端口锁，断开或退出时也存在同一类阻塞。

改动：

- `serial.rs` 新增 `serial-tx` 写线程与 mpsc 队列。`tx` 只校验状态并入队，
  不取端口锁、不做 I/O；按键、粘贴与宏发送立即返回。
- 写超时（`TimedOut`/`WouldBlock`/`Interrupted`）按 C# `SendToPtyAsync` 的
  catch 语义丢弃该包并继续，连接保持；日志按 2s 限频。其余错误置 Closed 并
  让读线程退出。
- `close()` 改用 `lock_within`，最多等 150ms 取端口句柄；取不到则放弃（连接
  已不可用，句柄留到进程退出），UI 线程不再无限阻塞。
- 新增回归测试 `tx_enqueues_without_waiting_for_the_port_lock`、
  `tx_ignores_closed_connection_and_empty_payload`、
  `lock_within_gives_up_when_held`。第一条在端口锁被占用时调用 `tx`，断言
  50ms 内返回且数据已入队。

实测（VM 会话 2，构建 36,379,136 B，2026-12-07 21:19:47，`cargo build` rc=0）：

- `enterprobe.ps1` 以 COM210（115200 8N1）打开会话，在终端区连按 10 次
  Enter，每次以 `SendMessageTimeout(WM_NULL, 4000ms)` 测消息泵延迟：
  0/16/31/0/16/0/31/16/31/16 ms，进程 `Responding=True`；开串后与窗口调整后
  均为 0 ms。CPU 累计由 3.28 s 增至 6.95 s，没有停摆。
- 截图 `enter-tx2-open.png`（1920×1080，144,342 B，SHA-256
  `07e11b7a3e4bc0a86a1abcd2384de809d58cb02d7ef4f9c6300dfcbc52dc3f3b`）、
  `enter-tx2-mid.png`（1920×1080，144,322 B，
  `6bffd781915bf89502b2efb1a2066f68ed5b300379e72a3d07d8f51231185d70`）、
  `enter-tx2-end.png`（1920×1080，144,395 B，
  `d684636a64f0a343f09804ce5b59b340e1ca38548391ef10e91ec0cfa8e24e45`）与
  `enter-tx2-resized.png`（1920×1080，140,263 B，
  `5a7a62ca06ed0c6f36cef89f8d5a26533a9db0d7a06e45ca56de185e7e770a62`）。
- COM210 没有数据源，回车不会得到回显；终端不回显按键是 VT 终端的既有行为，
  与 C# 相同。本次验证对象是「按键后窗口仍响应」，不是回显内容。

黑边与拖动：

- VM 上未能复现独立于 UI 线程停摆的黑边。真实鼠标拖动与 `SetWindowPos` 两种
  路径下窗口内容均可完整重绘；`DragFullWindows=0`，拖动期间只显示边框、松开
  后才一次性改变大小，属该机会话的桌面设置，不能据此判断用户环境。
- 用户黑边截图 431×1026，内容为 SSH 会话的 SFTP 侧栏（宽 360），x=360..430、
  y=26..1024 为 (8,8,8)。该色值与 eframe 默认清屏色
  `(12,12,12,180)` 叠在黑底上的结果一致，说明该区域没有被 egui 绘制；窗口
  宽度 431 也小于当前构建的最小宽度 500。结合「未响应」截图（1915×569，同一
  COM210 会话），首要判断仍是 UI 线程停摆后保留的旧帧与未完成的贴靠/缩放。
- 待用户以新构建复测拖动。若仍出现，需要补充构建版本、显示器缩放比例、窗口
  操作方式（拖标题栏贴靠 / 拖边框改变大小 / 拖侧栏分隔条）与复现录屏。

残余：

- `send_break` 仍在 UI 线程取端口锁执行 `set_break`/`clear_break`（中间 250ms
  睡眠不持锁），驱动卡死时仍可能阻塞。`tcp.rs` 与 `telnet.rs` 的 `tx` 也仍是
  同步写，对端不读导致发送缓冲满时会阻塞 UI 线程。两者均记为后续项。

## SFTP 分栏拖动与窗口几何持久化（T44）

现象（用户复现录屏 `/home/zlgmcu/tftp_dir/test.mp4`，1710×830、24 fps、
20.5 s、492 帧）：

- 拖动 SFTP 侧栏右缘后，侧栏与右侧内容区之间出现纯黑竖带，色值 RGB(5,5,5)，
  x=895..964（70px），纵向自标题栏下沿至窗口底边（y=327..771）。同一帧内
  侧栏内容止于 x=894，右侧内容区的标签条自 x=965 起；以窗口左缘 x≈535 计，
  竖带占窗口内 x=360..429。该竖带在拖动中出现三次：帧 151–175（25 帧，
  约 1.0 s）、215–232（18 帧，约 0.75 s）、401–440（40 帧，约 1.7 s），
  拖动结束后消失。
- 关闭窗口后重新打开，窗口回到默认 850×500，配置中的 1052×742 不生效。

原因：

- SFTP 页是唯一用 egui 面板自带拖拽调整宽度的页面（`default_size`、
  `min_size`、`max_size` 加面板边缘的 resize 热区）。拖动中该页侧栏的绘制
  范围与后续内容区的布局起点不一致：实测侧栏内容止于窗口内 x=359，内容区
  自 x=430 起，中间 70px 没有任何绘制，露出 eframe 清屏色。会话页用 3px
  自绘分栏条加 `exact_size`，同一状态下边界连续。
- 3px 分栏条的拖拽把 `Response::drag_delta()` 的逐帧增量叠加到按下时的固定
  宽度上。连续拖动时每帧都按「起点宽 + 本帧增量」重算，侧栏只在起点附近
  抖动，无法跟随指针。
- 窗口尺寸：Rust 的 `AppConfig` 没有 `window` 字段，`base_viewport()` 固定
  850×500，退出时也不写盘。C# 的 `WindowConfig{width,height,maximized}` 在
  关闭窗口与切换最大化时由 `PersistWindowSize()` 写回，启动时由
  `ApplyWindowSizeConfig()` 恢复。

改动：

- `comtool-core/config.rs`：新增 `WindowConfig`（默认 850×500、不最大化，
  `extra` 原样保留未知字段），`AppConfig` 增加 `window`；`config_roundtrip`
  的测试配置补 1024×716 与 `maximized=true` 并断言往返一致。
- `main.rs`：`base_viewport(&WindowConfig)` 按配置设置内尺寸与最大化状态，
  小于 C# 下限 500×320 时取下限；建窗前先读一次配置。
- `app.rs`：`observe_window_geometry()` 每帧记录非最大化时的内尺寸，最大化
  状态变化时立即写回；`on_exit()` 写回；首次拿到监视器尺寸时按整块屏幕
  夹取一次（近似 C# `FitWindowToPrimaryScreen`）。
- `app.rs`：分隔条绘制抽为 `draw_splitter()`，位置取侧栏占位之后的
  `available_rect` 左缘，宽度按 `PointerState::total_drag_delta()` 的累计位移
  计算；命中区在 3px 列两侧各扩 3px，绘制宽度仍为 3px。
- `sidebar.rs`：SFTP 页改用 `exact_size(按窗口宽夹取的宽度)` 并关闭面板自带
  resize，宽度取 `browser_sidebar_width`（默认 460、区间同 C#
  `_browserSidebarWidth`，只保留在内存、不写 config）；会话页面板同样关闭
  resize，避免与自绘分栏条争用指针。
- 新增 `devshot.rs`：应用内截图钩子（`COMTOOL_RS_SHOT_DIR`、
  `COMTOOL_RS_SHOT_EVERY_MS`），直接取 egui 渲染结果写 PNG。桌面会话断开时
  GDI 抓屏全黑，验收图片改由该钩子采集。

实测（VM 172.16.66.163；debug 构建 85,284,864 B，2026-12-08 00:30；release
构建 36,402,176 B，2026-12-08 00:41）：

- 窗口几何（`winsize.ps1`，release 构建）：配置 900×560 → 客户区 900×560；以
  `SetWindowPos` 改到 1000×640 后正常关闭（退出码 0）→ config
  `window={1000,640,maximized:false}`；重启客户区 1000×640；最大化后关闭 →
  config `window={1000,640,maximized:true}`；再启动客户区 1920×1080、
  `IsZoomed=true`。debug 构建在 00:33 的运行得到相同结果。
- SFTP 分栏（`sftpdrag.ps1`，900×560）：采集 24 帧，其中 21 帧为启动即最大化
  时的 1920×1080，另有 3 帧为脚本把窗口改为 900×560 之后。两种尺寸下侧栏背景均止于
  x=459，x=460..462 为 3px 分栏条，终端自 x=463 起，边界两侧没有
  RGB(5,5,5) 或其它未被绘制的列。
- 拖动路径由进程内合成指针事件覆盖：`splitter_follows_pointer_absolute_movement`
  以 `PointerMoved`/`PointerButton` 事件把 SFTP 栏从 460 拖到 400、再拖回
  480，逐帧断言「侧栏占位等于本帧宽度、紧随其后 3px 为分栏条」；修复前同一
  事件序列下宽度停在 460。
- VM 会话 2 处于断开状态，没有接收输入的桌面，`PostMessage` 与
  `mouse_event` 注入的鼠标事件不生效（拖动前后侧栏均为 460，进程
  `Responding=True`），因此未在 VM 上重放真实鼠标拖动。

残余：

- `FitWindowToPrimaryScreen` 只按整块屏幕夹取，未扣除任务栏；C# 用
  `Screen.WorkingArea`。
- SFTP 侧栏宽度按 C# 语义只保留在内存，重开回到 460。
- release 产物未覆盖 `C:\Users\zhangrui\COMTool-Rust\comtool-app.exe`：该文件
  正由用户运行中的实例（PID 3336）占用，新产物暂存为
  `comtool-app-t44-release.exe`。
- `send_break` 与 `tcp`/`telnet` 的同步写仍为后续项（见 T43 残余）。

## 验证

- 本机 `cargo test --workspace`：53 个测试目标、671 项通过、0 失败（T41 新增
  `palette_matches_mobaxterm_theme` 与 `glyph_origin_uses_shared_baseline_across_faces`，
  T42 新增 `conn_dialog_geometry_matches_csharp`、
  `edit_session_sets_window_title_like_csharp` 与
  `conn_text_edit_matches_csharp_height`，T43 新增
  `tx_enqueues_without_waiting_for_the_port_lock`、
  `tx_ignores_closed_connection_and_empty_payload` 与
  `lock_within_gives_up_when_held`；T44 新增 `window_config_defaults_match_csharp`、
  `window_config_loads_csharp_values_and_round_trips`、
  `base_viewport_restores_saved_size_and_maximized`、
  `base_viewport_clamps_to_minimum_size`、
  `sftp_sidebar_uses_browser_width_for_layout`、
  `sftp_sidebar_splitter_drag_keeps_browser_width_in_memory`、
  `splitter_follows_pointer_absolute_movement`、
  `window_geometry_persists_on_exit`、
  `fit_window_to_monitor_clamps_only_when_needed` 与 `disabled_without_env`）。
- 本机 `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- VM `cargo build -p comtool-app`：T18–T21 产物 84,942,336 B（2026-12-05 13:55:03）；
  T22 产物 84,965,376 B（2026-12-05 16:55:49）；T23 产物 84,974,592 B
  （2026-12-05 17:50:23）；T24 产物 85,022,720 B（2026-12-05 18:27:58）；
  T25 产物 85,030,912 B（2026-12-05 18:58:39）；T26 产物 85,030,912 B
  （2026-12-05 22:29:38）；T27 产物 84,896,256 B（2026-12-05 23:12:44）；
  T28 产物 84,918,272 B（2026-12-07 00:15:54）；T29 产物 84,954,624 B
  （2026-12-07 01:14:54）；T30 产物 84,979,712 B（2026-12-07 02:45:06）；
  T31 产物 85,079,040 B（2026-12-07 09:31:48）；T32 产物 85,086,208 B
  （2026-12-07 10:26:12）；T33 产物 85,112,832 B（2026-12-07 10:56:43）；
  T34 产物 85,157,376 B（2026-12-07 11:43:17）；T35 产物 85,183,488 B
  （2026-12-07 11:55:00）；T36/T37 产物 85,201,408 B（2026-12-07 12:35:51）；
  T38 产物 85,208,064 B（2026-12-07 14:12:11）；T39 产物 85,209,600 B
  （2026-12-07 15:26:46）；T40 产物 36,382,208 B（2026-12-07 16:29:58）；
  T41 产物 36,380,160 B（2026-12-07 17:12:01）；T42 产物 36,360,704 B
  （2026-12-07 20:04:28）；T43 产物 36,379,136 B（2026-12-07 21:19:47）；
  T44 调试构建 85,284,864 B（2026-12-08 00:30）、release 构建 36,402,176 B
  （2026-12-08 00:41，两次构建均无告警输出）。
  每轮 rc=0，无 `warning`。T40 产物小于此前的 85 MB 记录：仓库
  `Cargo.toml` 的 `[profile.release]` 仅设 `opt-level = 3`，未包含调试信息；
  本轮同步后的全量链接结果即为 36 MB。部署路径
  `C:\Users\zhangrui\COMTool-Rust\comtool-app.exe`。
- 串口读超时、ICMP 目标地址与扫描窗口居中（`201bc53`、`4da98cc`、`0d84d9e`）：
  COM196 以 115200 打开后保持「已连接」；`192.168.90.1-254` 全段扫描只列出
  6 台主机且均有开放服务；网络与端口扫描在加宽窗口内水平居中，端口扫描
  默认 820×480 下表单与结果框位置不变（`shot-t40-port.png`）。
- 截图（VM 会话 1，1038×730）：
  - `shot-t20d-term-menu.png`：菜单 232×616，底色/边框/分隔线与 C# 一致，
    子菜单箭头与 C# 同形。
  - `shot-t21b-term-font.png`：字体对话框，下拉框/数字框白底 `#666666` 描边。
  - `shot-t21b-term-settings.png`：重配置对话框，未勾选复选框白底灰边。
  - `shot-t21b-settings-implicit.png`：行尾开关为 true 的 config，复选框蓝底白勾。
  - `shot-t22-conn-serial.png`、`shot-t22-macro-edit.png`、`shot-t22-servers-panel.png`：
    连接、宏编辑、服务器设置中的下拉框/数字框/复选框样式。
  - `shot-t22-term-font.png`：与 T21 截图 SHA-256 相同，确认共享模块无回归。
  - `shot-t23-macro-edit.png`、`shot-t23-macro-step.png`：宏编辑与步骤编辑终版。
  - `crop-t23i-macro-side.png`、`crop-t23i-step-side.png`：C#/Rust 客户区左右对照。
  - `shot-t24-macro-step.png`、`shot-t24-term-font.png`、`shot-t24-servers-tftp.png`：
    T24 数字框调节按钮的步骤编辑、字体对话框与服务器 TFTP 页。
  - `crop-t24-font-num-compare.png`、`crop-t24-step-num-compare.png`、
    `crop-t24-classic-num.png`：数字框放大对照。
  - `crop-t25-num-input.png`：字体字号框键盘/滚轮调节五态 3× 放大
    （14.5→16→13.5→14.5→12.5）。
  - `shot-t26d.png`、`crop-t26-macro-edit.png`：T26 宏编辑列表终版与
    C#/Rust 客户区左右对照。
  - `shot-t27-tabbar.png`、`shot-t27-rail-collapsed.png`：T27 标签条无菜单按钮；
    点击会话 rail 图标折叠为 40px 轨道。
  - `shot-t27-sftp-collapsed.png`、`shot-t27-sftp-reopened.png`：T27 SFTP 图标
    点击收起与再次展开。
  - `shot-t27-detach.png`：T27 双击标签脱离后主窗口空态。
  - `shot-t28-scrollbar.png`：T28 16px 滚动条默认显示，轨道/滑块/箭头配色与
    像素位置见上。
  - `shot-t28-menu.png`、`shot-t28-submenu.png`：T28 主菜单与「终端显示」子菜单
    6 项启用态，子菜单外框 232×190。
  - `shot-t28-noscroll3.png`：T28 滚动条隐藏，16px 归还终端网格。
  - `shot-t28-title3.png`：T28 设置终端标题对话框。
  - `shot-t28-readonly.png`：T28 只读终端菜单项选中、「粘贴」置灰。
  - `shot-t29-menu.png`：T29 终端菜单，录制输出（y=450）、保存到文件（y=480）、
    事件日志（y=708）启用，RTF 复制与打印置灰。
  - `shot-t29-eventlog.png`：T29 事件日志对话框，780×504 外框、757×425 文本区、
    尾部 200 行与「刷新」「关闭」88×30 按钮。
  - `shot-t30-special3.png`：T30 SSH 特殊命令子菜单，232×190，Break 置灰。
  - `shot-t30-more3.png`：T30「更多信号」14 项，232×430。
  - `shot-t30-tcp2.png`：T30 TCP 会话只启用 SIGINT 与「更多信号」。
  - `shot-t30-error3.png`：T30 发送失败错误框，440×190、96×30 确定按钮。
  - `shot-t31-menu.png`：T31 终端拖拽选区后的菜单，RTF 复制与打印启用。
  - `shot-netfin2.png`、`shot-portfin.png`：T32 网络扫描（880×540）与端口扫描
    （820×480）终版，按钮、表头分隔线与结果区位置逐像素对齐 C#。
  - `shot-t33-confirm.png`、`shot-t33-confirm-note.png`：T33 移除会话确认框
    436×172 与带密码备注的 436×194 版本；`cs-ref-confirm.png` 为 C# 对照。
  - `shot-t34-sshpw-empty2.png`、`shot-t34-sshpw-typed.png`：T34 SSH 密码框
    空态与输入态（390×190）；`cs-ref-sshpw.png`、`cs-ref-sshpw3.png` 为 C# 同状态对照；
    `ui-t34-sshpw-empty-compare.png`、`ui-t34-sshpw-typed-compare.png` 为左右对照图。
  - `shot-t35-login-empty.png`、`shot-t35-login-typed.png`：T35 登录框空态与
    用户名 `alice` 输入态（390×230），OK 由置灰变为可用；`shot-t35-sshpw-empty.png`
    为密码形态回归截图（390×190）。
  - `shot-t36-sftp-off.png`、`shot-t36-sftp-on.png`：T36 SFTP 底部
    「远程监控」通栏开关未选中与选中态（1038×730，147,509 B / 153,012 B）。
  - `shot-t37-monitor-off.png`、`shot-t37-monitor-on.png`：T37 监控关闭时
    状态栏无顶部分隔线、开启时五段监控盒（1038×730，147,060 B / 152,978 B）；
    `cs-ref-monitor-off.png`、`cs-ref-monitor-on2.png` 为 C# 同状态对照；
    另采 1700px 宽补充图 `shot-t37-wide.png`、`cs-ref-monitor-wide.png`，
    用于确认 1038px 下未显示的正常运行时间与分区段确实存在（见上文）。
  - `shot-t38-page2.png`、`shot-t38-hold2.png`：T38 滚动条轨道空白区按住
    80ms 与 1200ms 的滚动态（1038×730，123,914 B / 124,139 B）；顶端行号
    218 对 163，确认单击一屏与按住连续逐行。
  - `shot-t39-error5.png`：T39 错误框按钮（1038×730，43,530 B），绿勾 12px、
    `#16a34a`、距文字 6px，按钮 96×30 水平居中；`cs-ref-error-menu.png`
    为 C# 同对话框参照（1038×730，23,217 B）。
  - `shot-t40-error5.png`：T40 错误框外框（1038×730，43,591 B，SHA-256
    `e852afa8…`），外框 442×222，按钮相对外框顶边 175px、底边 17px，与 C#
    参照相同；`cs-ref-error-menu.png` 外框同为 442×222。
  - `shot-t40-net.png`、`shot-t40-net-wide2.png`：ICMP 目标地址修正后的
    192.168.90.1–254 扫描结果（6 台主机，均有开放服务），以及窗口加宽到
    1645×803 后内容水平居中、左右留白对称。
  - `shot-t40-port.png`：端口扫描默认 820×480 下的回归复核（28,990 B），
    表单与结果框位置未变。
  - `shot-t40-serial.png`：COM196 以 115200 打开后保持「已连接」，读超时
    不再判为断线。
  - `shot-t41-term3.png`：T41 终端中英混排基线与 MobaXterm 配色终版
    （1038×730，47,518 B，SHA-256 `9f6f974a…`）；CJK 顶差 −1px、底差 +2px，
    背景 `#1c1c1c`、前景 `#ececec`。
  - `shot-t42i.png`：T42 连接设置独立窗口客户区（380×500，15,503 B，SHA-256
    `65734c0a…`），GroupBox、字段、复选框与按钮坐标与 C# 参照相同；
    `cs-ref-r50-dialog.png` 为 C# 同窗口客户区（380×500，16,425 B，SHA-256
    `78ee12ca…`）。
  - `shot-t42i-ssh.png`：T42 SSH 页（380×500，13,025 B，SHA-256 `9770279d…`），
    文本框 28px 且文字垂直居中，Key file 121 + 间距 4 + 30×28 浏览按钮。
  - `shot-t42i-drag.png`：从系统标题栏拖动 +60,+40 后的同一窗口（380×500），
    SHA-256 与 `shot-t42i.png` 相同，内容未变。
  - `shot-t42termset.png`：`checkbox_row` 改为 20×20 后的重配置对话框复采
    （1038×730，57,418 B，SHA-256 `5360fd30…`），复选框与文案无重叠。
  - `shot-t18-find.png`：查找输入框 2px `#0078d7` 聚焦边框。
  - `shot-t18-serial-filter.png`：配置含 COM202/COM9/COM210，扫描成功时仅显示
    COM202/COM210。
  - `shot-cs14-filter.png`：同配置的 C# 临时实例，与 Rust 侧栏一致隐藏 COM9；
    图像 SHA-256 与此前 `shot-cs14-sessions.png` 相同，证明 C# 同样过滤且渲染未变。
  - `phase-1-restored.png`…`phase-5-restart-maximized.png`：T44 窗口几何五阶段，
    由应用内截图钩子抓帧。`phase-1-restored.png` 900×560（30,027 B，SHA-256
    `f9c6c356…`）为按配置恢复；`phase-2-resized.png`、`phase-3-restart.png`
    1000×640（均 33,044 B，`c0d44d0a…`，两帧字节相同）为改尺寸后关闭与重启
    恢复；`phase-4-maximized.png`、`phase-5-restart-maximized.png` 1920×1080
    （均 61,765 B，`b1582977…`）为最大化关闭后与重启后。
  - `shot-0024.png`：T44 SFTP 页 900×560（235,565 B，SHA-256 `5751f369…`），
    侧栏背景止于 x=459，x=460..462 为 3px 分栏条，终端自 x=463 起。
- 原 C# 实例 PID 33400 在本轮开始前已随 VM 重启消失；T32/T33 的 C# 参照使用
  `--selftest-r70` 临时实例，T34/T39 的 C# 参照使用独立配置目录的临时实例，均按 PID
  终止；Rust 实例均按 PID 终止，未触碰用户运行中的 C# 实例。
