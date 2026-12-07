# COMTool Rust 全量对等路线图（M2–M5）

日期：2026-11-30（更新：2026-12-05）。状态：M1、M2、M3、M4、M5 已交付；M5 的 UI 原生修复与截图验收完成。
上位文档：`docs/superpowers/specs/2026-11-30-comtool-rust-m1-design.md`（M1，已交付）。
对等基线：C# COMTool v0.01（源码 `avalonia/src/`，参考视频 `/home/zlgmcu/tftp_dir/test.mp4`，139s 录屏）。

## 1. 背景与目标

M1 已交付串口 + SSH 终端核心（VT 仿真 / 256 色 + truecolor / 回滚 / CJK 垂直对齐 / 多 Tab / config.json 双向兼容 / DPAPI 凭据互读 / headless 自检）。M1 验收时发现 C# v0.01 实际功能远超 MobaXterm 基线：含网络服务器套件（9 项）、SFTP 文件浏览器、网络/端口扫描器、系统监控状态栏、宏系统、终端搜索、主题、语法高亮、Zmodem 等。本 spec 定义 Rust 版达到 C# v0.01 全量对等的里程碑分解、技术路线与验收线。

终局：Rust 版与 C# v0.01 功能对等，C# 版可退役。

## 2. 对等范围（C# v0.01 功能清单，均已源码核实）

### 2.1 会话类型（5 种，MainWindow.axaml 新建会话菜单）

| 类型 | 参数（C# New session 对话框） |
|---|---|
| Serial | Port 下拉 / Baudrate / Databytes / Parity / Stopbits / Flow control / rts / dtr 勾选 |
| SSH | Host / Port / User / Key file（文件选择）/ Password / Remember password |
| Telnet | Host / Port(23) / User / Alias / Password / Remember password |
| TCP | Host / Port |
| Local terminal | 本机 shell |

### 2.2 终端功能

- ANSI/VT100/VT220 全序列、256 色 + truecolor、回滚、清屏（M1 ✓）
- CJK 垂直对齐（M1 ✓，r77 判据 + raw4 像素自检）
- 终端内搜索：SearchBox + 计数 + 上/下一处 + 关闭（MainWindow.axaml 376-421 行）
- 语法高亮：`COMTool.Terminal/Highlight/`（SyntaxHighlightRules、TerminalHighlighter、MobaKeywordHighlighter）
- Zmodem 收发：`COMTool.Zmodem/`（ZmodemCodec/Crc/Detector/FileName/Reader/Receiver/Sender/Stream/Io，含 sz/rz 检测）
- 明/暗主题切换（菜单项 Light/Dark theme）

### 2.3 SFTP 文件浏览器（SSH 会话侧栏，SshBrowserPanel 挂载 SftpPane）

- 文件列表：名称 / 大小(字节) / 修改日期 / 权限 / 所有者五列，目录导航
- 上传 / 下载
- 图片查看器（SftpImageViewerWindow）、文本查看器（SftpTextViewerWindow）
- 权限设置对话框（SftpPermissionsWindow，r63 异步应用语义）、文件属性对话框（SftpPropertiesWindow）

### 2.4 网络服务器（Servers management，9 行；源码注释：7 真引擎 + 2 占位）

| 行 | 引擎 | 说明（视频 + 源码） |
|---|---|---|
| TFTP 服务器 | 真 | 基于 TFTP 的下载服务，根目录可配（`tftp -c <MyComputerName>`） |
| FTP 服务器 | 真 | 用户名默认当前系统用户 |
| HTTP 服务器 | 真 | 静态文件服务 |
| SSH/SFTP 服务器 | 真 | SSH 服务端 |
| Telnet 服务器 | 真 | Telnet 服务端 |
| NFS 服务器 | 占位 | 仅在服务器输出中报告状态 |
| VNC 服务器 | 占位 | 仅在服务器输出中报告状态 |
| Cron 服务器 | 真 | 定时任务（含开机自启 adopt 逻辑） |
| Iperf 服务器 | 真 | 调用 `iperf3.exe -s -p <port>`，输出日志（视频 0:35 实证） |

每行：启动/停止/配置三按钮 + 服务器输出日志（500 行上限）+ 可选超时自停（默认 3600s）。

### 2.5 网络诊断

- 网络扫描仪（NetworkScanWindow）：IP 地址 + 「仅扫描已开放端口 / 扫描端口范围(1–65535)」两种模式，Start Scan / 停止
- 端口扫描仪（PortScanWindow）：单主机端口扫描

### 2.6 系统监控（状态栏，MainViewModel.Monitor.cs 541 行）

- 指标：主机名 / CPU% / RAM(已用/总) / 网络上传 / 网络下载 / 正常运行时间 / 磁盘分区
- 右键菜单：复制 / 保存到文件 / 各指标显示隐藏（host/cpu/ram/netup/netdown/uptime/partitions 七项 ToggleType=CheckBox）

### 2.7 宏（MainViewModel.Macros.cs 281 行 + 两个窗口）

- 录制（MacroRecordingSession）/ 执行 / 重命名 / 编辑 / 复制 / 删除 / 热键绑定
- 导入 / 导出
- 宏编辑器窗口（MacroEditorWindow）+ 步骤编辑器对话框（MacroStepEditorDialog）
- 侧栏宏行 + 主窗宏横幅按钮（MacroBannerActionButton）

### 2.8 其他

- Tab 多会话：打开/关闭/切换/状态保留、Reconnect now（M1 ✓）
- 侧栏「User sessions」：单一列表按类型分组（串口/SSH），会话项 = 名称 + 参数副标题（串口 `115200 8N1`、SSH `user@host:port`），`+` 新建，右键 Remove session（确认框，如「Remove this serial session? COM210」）
- 新建会话对话框：按类型分表单（Serial: Port 下拉/Baudrate/Databytes/Parity/Stopbits/Flow control/rts·dtr；SSH: Host/Port/User/Key file/Password/Remember password；Telnet: Host/Port/User/Alias/Password；TCP: Host/Port；Local），串口实时枚举只出现在该对话框 Port 下拉
- 关于对话框（About COMTool 菜单项）

## 3. 里程碑分解

### M2：文件传输与会话补全（日常工作流核心）

范围：
1. TFTP 服务器
2. FTP 服务器
3. HTTP 服务器
4. SFTP 文件浏览器（列表 / 导航 / 上传下载 / 图片查看 / 文本查看 / 权限 / 属性）
5. Zmodem（串口 sz/rz 收发）
6. Telnet 会话（客户端）
7. TCP 会话
8. Local terminal 会话（Windows ConPTY / Linux PTY）
9. 会话模型统一（侧栏对齐 C#「User sessions」：按类型分组 + 名称/参数副标题 + 右键 Remove session 确认框 + 新建对话框按类型表单；实时端口枚举只留在新建对话框 Port 下拉，移除侧栏「检测到的串口」独立列表）

依赖：M1。

验收线（VM 实机）：
- TFTP：板端 `tftp <VM-IP> -c put xxx` 成功，Rust 端服务器日志可见
- SFTP：浏览 172.16.66.48 的 /home，上传/下载各一文件，图片/文本查看器打开成功（已完成：浏览器、上传/下载 2 MiB、冲突、取消、图片/文本查看、权限、属性共 10 场景截图；上传/下载 SHA-256 一致；计划与截图哈希见 `2026-12-01-comtool-rust-m2-wp5.md`）
- Telnet：连 172.16.66.48:23 可交互
- TCP：连本机监听端口回显正常
- Local terminal：打开 cmd.exe 可执行命令
- Zmodem：TCP 回环收发/取消已在 VM 完成（截图与 SHA-256 一致）；串口连板子、板端 `sz` 落盘待设备
- 侧栏：单一会话列表，新建对话框含 5 种类型表单，与 C# 逐项对齐

### M3：网络诊断与服务器扩展（已完成 2026-12-02）

范围：
1. 网络扫描仪（IP + 端口范围/仅开放端口两模式）
2. 端口扫描仪
3. Iperf 服务器（调用 iperf3.exe，缺失时提示）
4. SSH/SFTP 服务器（russh 服务端模式）
5. Telnet 服务器
6. Cron 服务器（定时命令 + 自启 adopt）
7. NFS / VNC 占位行（状态报告，同 C#）

依赖：M2（服务器宿主框架 + 配置存储 + 日志组件）。

验收线：
- 网络扫描 172.16.66.1–254 段能列出存活主机 + 开放端口（已完成 2026-12-02：VM 实测 77 台在线设备、7 列服务状态，截图 `wp6-netscan.png`；C# 同参对比按偏离 2 改为与本机监听表自校验）
- 端口扫描 172.16.66.48 1–1000 与 `ss -ltn` 全量比对一致（已完成 2026-12-02：22/111/139/445，截图 `wp6-portscan.png`；C# 同参对比见偏离 2）
- Iperf：板端 `iperf3 -c <VM-IP>` 出吞吐（已完成 2026-12-02：随包 `iperf3` 在 VM 起监听 5201，Linux 主机 172.16.66.48 实测 sender 71.7 Mbits/sec、receiver 64.9 Mbits/sec，截图 `wp8-iperf.png`；板端客户端待硬件到位后补测）
- SSH/SFTP 服务器：SFTP 客户端可列目录并读写（已完成 2026-12-02：paramiko 对 VM 2222 端口完成列目录 451 项、上传/读回/删除，字节一致；shell/exec 按 C# 行为拒绝；截图 `wp7-ssh.png`）
- Telnet 服务器：telnet 客户端连入可交互（已完成 2026-12-02：TCP 客户端回显 `hello wp7`，日志含连接与行内容；截图 `wp7-telnet.png`）
- Cron：配置任务按时执行，日志可见（已完成 2026-12-02：VM 会话 1 中以 `startWithApp=true` 自启，`* * * * *` 表达式触发命令写出 `wp8-cron-ok.txt`，日志含执行与 `结束 (exit 0)`，截图 `wp8-cron.png`；同一分钟去重为实现偏差，见 WP8 回填）
- NFS/VNC 行：启动后输出「占位」状态，与 C# 行为一致（已完成 2026-12-02：点击启动各写一行「暂未实现」，行保持未运行，截图 `wp8-nfs.png`、`wp8-vnc.png`）

### M4：体验增强

范围：
1. 状态栏监控（CPU/RAM/网速/运行时长/分区/主机信息 + 右键菜单 复制/保存/显隐）
2. 宏系统（录制/执行/编辑/重命名/复制/删除/热键/导入导出 + 两个编辑器窗口）
3. 终端内搜索（上/下一处 + 计数 + 高亮）
4. 明暗主题切换（持久化）
5. 语法高亮（移植 MobaKeywordHighlighter 关键字规则）
6. 关于对话框

依赖：M2（UI 框架与布局定型后挂载）。

验收线：
- 状态栏指标与 C# 同机对照误差合理（CPU% 同量级、RAM 一致、分区一致）
- 宏：录制 3 步序列 → 保存 → 热键触发回放成功；导入/导出 roundtrip
- 搜索：raw4 回放内容中搜「主机名」命中并可上下导航
- 主题：切换后整窗一致，重启保持
- 高亮：SSH 会话 shell 提示符/关键字着色与 C# 规则一致

交付（2026-12-03）：WP1–WP5 已按计划回填，本机 53 个测试目标、534 项通过，`clippy -D warnings` 无告警；VM 原生构建后复跑验收脚本通过。全分支评审的模态输入、宏定位、关键字大小写、监控停止阻塞等问题已修复（`d201cea`），逐项说明见 `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp5-report.md` 的「评审修复」节。标签配色已按 C# 主题资源校准（`02d5f7a`），浅色选中渐变以中点纯色近似；WP2 与 WP5 截图已重拍。

### M5：UI 原生修复（字体清晰度 + C# 视觉对齐）

范围：
1. 显式注册 Microsoft YaHei UI / Consolas / FontAwesome 到 egui，UI 字号阶梯对齐 C# 12px 基准；
2. 终端字号/字体族接入 `config.json`（含 13.5→14.5 迁移）与 Ctrl+滚轮缩放；
3. 主窗口尺寸/标题/图标、侧栏/标签条/状态栏/空态、通用控件与 SFTP 工具栏、对话框与独立窗口尺寸对齐 C# 源码数值；
4. 逐屏 C#/Rust 对照截图与字体 4× 放大对比。

验收线：本机 `cargo test --workspace` 全绿、`clippy -D warnings` 无告警；VM 构建并逐屏截图；终端清晰度由用户判定。

交付（2026-12-03）：T1–T8 已按计划完成，本机 53 个测试目标、546 项通过，`clippy -D warnings` 无告警；VM debug 构建并部署后完成 7 屏 Rust 截图与 11 屏 C# 参照（临时实例，按 PID 终止，原实例 PID 33400 未触碰）。用户查看 4× 放大对比后判定终端「清晰，验收通过」，未触发 2× 超采样；egui 无 hinting 的上限、服务器管理窗口内部排布、SFTP 工具栏折行等差异已逐条披露，见 `docs/superpowers/plans/2026-12-03-comtool-rust-ui-native-fix-report.md`。

补充（2026-12-04）：T9 关闭上述两项遗留差异——服务器管理窗口按 `ServersManagementWindow.axaml` 对齐左列 305、行高 40、名称列 153/边距 25、22×22 FontAwesome 按钮、欢迎页网络图标与居中底栏；SFTP 工具条的两个文字复选框改为 `f0c1`/`f06e` 图标 toggle，并补齐第二道分隔线，工具条保持单行。本机 53 个测试目标、549 项通过，`clippy -D warnings` 无告警；VM 重新构建并部署（81,943,552 B，2026-12-04 01:17:48），重拍服务器与 SFTP 截图。

补充（2026-12-04，T10）：SFTP 路径行按 `SftpPane.axaml` 改为橙色地球 `f57d` + 11px 路径输入 + 18×21 `f078` 菜单（上级目录/主目录），移除文字按钮；侧栏宽度改按 C# `BrowserSidebarWidth()` 的 `limit=max(300, W-260)` 计算下限与上限。本机 53 个测试目标、551 项通过，`clippy -D warnings` 无告警；VM 重新构建并部署（81,961,472 B，2026-12-04 08:58:55），重拍 SFTP 截图与对照图。报告 §7 余项为标题栏、字体 hinting、C# 参照尺寸、串口过滤、非 Windows 字体、Windows-only 构建告警与 debug 部署。

补充（2026-12-04，T11）：SFTP 列表按 `SftpPane.axaml` 补齐 18px 类型图标列（目录 `f114` `#d99820`、文件 `f016` `#6d6d6d`、链接 `f0c1` `#2b579a`）、18px 行高与 6px 内边距、权限列 54、`#f2f2f2` 行底、`#f7f7f7` 列头与 18px 上级行；工具条补 `#f4f4f4` 底与 1px `#d4d4d4` 下边框；`display_name` 改为仅符号链接追加 `@`；侧栏去掉 egui 默认 8px 水平内边距与 rail 分隔条。本机 53 个测试目标、553 项通过，`clippy -D warnings` 无告警；VM 重新构建并部署（81,966,080 B，2026-12-04 11:10:06），重拍 SFTP、双 tab 截图与对照图。

补充（2026-12-04，T12）：侧栏工具页与宏页按 `SessionSidebar.axaml` 改为 14px 标题 + 28px 标题行、左右 4/2 外边距与填满剩余高度的 1px 边框卡片；工具页三行 32px 高、`f013`/`f7c0`/`f1eb` 14px 彩色图标、18px 图标槽、13px 名称；宏页录制按钮高 30、内边距 8/4、禁用态 `#e6e6e6`/`#b4b4b4`，「已保存的宏」标题卡 25px、列表行 23px、名称 11px、热键 10px；主题新增 `card_bg`、`hover_bg`、`disabled_text`。本机 53 个测试目标、553 项通过，`clippy -D warnings` 无告警；VM 重新构建并部署（81,979,392 B，2026-12-04 14:35:27），以 C# 260px 侧栏临时实例重拍工具/宏页并生成上下对照图。

补充（2026-12-04，T13）：查找条按 `MainWindow.axaml:374-429` 对齐高 38、白底 1px 边框、圆角 3、内边距 8/4、外边距 9/9、子项间距 8，输入 220/13、计数 12 `#e65100`、按钮 60/60/56×26；SSH 浏览器页内容列左距按 C# `ApplySidebarMode` 改为 0，标签条、状态栏与查找条随之左移；ZMODEM 进度迁至状态栏右列（标签 12px 上限 220、150×14 进度条内显百分比、Cancel 90×24、间距 6，轨道 `#c0c0c0`、填充 `#0078d7`）；通用按钮改为 Fluent 半透明黑填充（20%/10%/40%），状态栏 Cancel 与查找条按钮底色分别为 `#c0c0c0`/`#cccccc`；侧栏关闭标签选择并为会话行加手形指针。本机 53 个测试目标、557 项通过，`clippy -D warnings` 无告警；VM 重新构建并部署（81,987,072 B，2026-12-04 17:26:30），生成 1038×730 同尺寸 C#/Rust 查找条与 ZMODEM 状态栏对照图。§7 余项增加输入框聚焦边框（Rust 1px `#00537d`、C# 2px `#0078d7`）。

补充（2026-12-04，T14）：侧栏会话页按 `SessionSidebar.axaml:61-213` 改为由头部与会话卡片组成的结构：28px 头部行（`f007` 15px `#5b8fd6`、14px 标题、24×24 accent 新建按钮、外边距 8/2/6/2），白底 1px `#b4b4b4` 圆角 3 卡片（外边距 4/0/2/0、内边距 2、填满剩余高度），26px 节标题与列 16,*,Auto 的 28px/31px 会话行（13px 状态着色图标、11px SemiBold 名称、10px 详情、右距 6 的 `Connecting...`），空态 12px。主题新增 `sidebar_section`/`session_name`/`session_detail`；移除侧栏与内容区之间的 1px 分隔线。串口描述改取 SetupAPI 友好名（`USB-SERIAL CH340 (COM202)`），下拉显示格式对齐 C# `SerialPortInfo.DisplayText`。本机 53 个测试目标、560 项通过，`clippy -D warnings` 无告警；VM 重新构建并部署（82,000,896 B，2026-12-04 18:13:14）。实测 1038×730：卡片左右边界 C# 44/257、Rust 扣除 8px 窗口边框后 44/257；标题、节标题、新建按钮与四行文字的纵向位置差不超过 1px；生成 2× 上下对照图。§7 删除「侧栏会话页未套用卡片结构」一项。

补充（2026-12-04，T15）：关闭自绘无边框标题栏。新增 `titlebar.rs` 绘制 35px 标题栏（19px logo 于 (6,8)、12px 标题起点 x=30、40px pin 起点 x=144、三个 35px 窗口按钮、底边 1px），支持拖拽移动、双击最大化、右键 Light/Dark/About 与八向边缘缩放；`with_decorations(false)` 对等 C# `WindowDecorations="None"`。用 C# `logo.ico` 预生成 `icon.res`，由 `build.rs` 仅在 Windows 目标链接，构建机不再依赖 `rc.exe`；注册 C# 同款 Material Design Icons 6 与 Phosphor 字体。BodyGrid 补右/下 10px 外边距与 3px 可拖分隔条（260–360，写 `sessionSidebar.width`），无标签时整条 TabHost 隐藏，空态改按 `*,20,6,20,6,32,2*` 定位，rail 按钮 40×44 且非选中态带 1px 下边线。本机 53 个测试目标、562 项通过，`clippy -D warnings` 无告警；VM 重建并部署（84,765,184 B，2026-12-04 19:42:14）。实测 1038×730：标题、logo、pin、窗口按钮、卡片边界与 rail 分隔线逐像素一致，空态第一行与按钮重合、第二行差 1px；部署包 PE 图标与 C# 逐像素一致。§7 删除「标题栏保留系统原生装饰」一项，新增无边框窗口 1px 阴影偏移与空态第二行 1px 两项。

补充（2026-12-05，T16）：关闭最后两项 P2。行尾仿真按 C# `LineEndingStream` 实现 `implicitCrInLf`（每个 LF 前补 CR）与 `implicitLfInCr`（裸 CR 补 LF、`\r\n` 不重复），变换位于 Zmodem 解包之后、写终端之前，保留 1 字节前瞻跨块判定，连接关闭时结算扣留的 `\r`；`TerminalConfig` 建模两字段，config 与 C# 双向兼容。字体设置提供 C# 同款 5 个字体族与 8–48 字号，缺失族回落 `PRIMARY_FAMILIES` 且 CJK 回退链恒保留，确认后即时应用到全部终端并写盘。终端 Shift+右键菜单补齐 19 项 + 4 分隔线，接通复制、复制全部、粘贴、查找、字体设置、语法高亮、执行宏、录制宏、Zmodem 收发、更改终端设置与编码，其余置灰；普通右键为有选区复制并清选区、无选区粘贴。本机 53 个测试目标、578 项通过，`clippy -D warnings` 无告警；VM 重建并部署（84,889,088 B，2026-12-05 04:54:39），原 C# 实例未触碰，生成菜单、字体设置、实时终端重配置三组 C#/Rust 对照图。残余差异为 egui 菜单/对话框行高较 Fluent 紧凑，以及按本轮范围置灰的菜单项，见报告 §7。

补充（2026-12-05，T18）：关闭报告 §7 中三项代码可对齐差异。侧栏串口列表按 C# `LoadSessions` 在扫描成功时只显示实际存在的端口，配置与会话不删除；扫描改为每 2 秒后台线程执行，失败保留旧端口表，标志一旦成功不回退。输入框聚焦边框取 egui `TextEdit` 实际使用的 `Visuals::selection.stroke`，设为 2px `#0078d7`。终端菜单外框改为 230×616（C# 当时按 230×615 估计），行距 30、分隔线相邻项中心距 38–39；字体设置与重配置对话框客户区内容改为 420×201 与 560×279（C# 420×202 与 560×280）。本机 53 个测试目标、579 项通过，`clippy -D warnings` 无告警；VM 重建并部署（84,945,920 B，2026-12-05 13:11:23）。配置含 COM202/COM9/COM210 时 Rust 与 C# 临时实例均只显示前两者，C# 截图哈希与此前参照一致。§7 余项为 1px 阴影、空态 1px、hinting、C# 参照尺寸、非 Windows 字体、debug 构建与 egui 控件外观（菜单底色/分隔线色、下拉框与复选框绘制）。

补充（2026-12-05，T19）：复核 C# 菜单截图像素，外框实为 232×615，T18 按文字描述取 230 少了 2px；终端菜单内容宽恢复为 218，弹层单独设置底色 `#f2f2f2`、边框 `#747474`、圆角 4，分隔线改为自绘 1px `#919191` 并左右缩进 12px，不改全局样式。实测外框 232×616，文字行与 C# 偏差 ≤1px；本机 53 个目标、579 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（84,947,456 B，2026-12-05 13:22:53）。§7 余项为 1px 阴影、空态 1px、hinting、C# 参照尺寸、非 Windows 字体、debug 构建与 egui 子菜单箭头/下拉框/数字框/复选框绘制差异。

补充（2026-12-05，T20）：终端子菜单箭头按 C# 像素实测改为自绘 8×16 细折线（半宽 3、半高 7、1.3px 描边），替换 `SubMenuButton` 默认实心三角；实测外接矩形 x 812–819、y 300–315，与 C# 逐像素相同。本机测试与 `clippy -D warnings` 全绿，VM 重建并部署（84,931,584 B，2026-12-05 13:44:15）。§7 删除子菜单箭头一项。

补充（2026-12-05，T21）：终端字体/重配置对话框内下拉框、数字框改为白底、1px `#666666` 描边、2px 圆角，下拉箭头改自绘 12×6 折线；复选框改为 18×18，未勾选白底灰边，勾选整块 `#0078d7` 加白色勾。改动通过闭包内临时 `Visuals` 与自绘控件实现，不触碰全局样式；C# 数字框右侧上下调节按钮当时未实现（T24 补齐）。实测边框 rgb(102,102,102)、箭头 12×6、勾选 rgb(0,120,215)，控件位置偏差 ≤2px。本机 53 个目标、579 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（84,942,336 B，2026-12-05 13:55:03）。§7 余项为 1px 阴影、空态 1px、hinting、C# 参照尺寸、非 Windows 字体、debug 构建、其余窗口的控件视觉与数字框上下调节按钮。

补充（2026-12-05，T22）：把 T21 的 `with_field_style`、`combo_chevron`、`checkbox_row` 提取为 `field_style.rs`，覆盖新建连接、宏编辑/步骤编辑、SFTP 冲突提示与服务器设置的下拉框、数字框、文本框和复选框；仍为闭包内临时覆盖，不改全局 `WidgetVisuals`。终端字体对话框截图与 T21 哈希相同，无回归。本机 53 个目标、579 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（84,965,376 B，2026-12-05 16:55:49）。§7 余项收窄为数字框上下调节按钮、宏编辑/步骤编辑内部布局与 4–5px 的窗口外框差异。

补充（2026-12-05，T23）：宏编辑按 C# `MacroEditorWindow.axaml` 对齐 `Grid Margin="12"`、名称行 8px、列表列 `*`、右列间距 6、底行 10px；列表行高 40、选中 `#99c9ef`、文本左距 15，右侧按钮 132×29、快捷键下拉 140×32、底部按钮 80×29。步骤编辑按 `MacroStepEditorDialog.axaml` 对齐外边距 14、子面板缩进 24、控件高 32、数字框 90/120、按钮 80×29，文本框改单行，移除多余分隔线；新增 20×20 单选项用于宏步骤与端口扫描。实测步骤编辑客户区文本框/数字框/单选项/按钮与 C# 偏差 ≤2px；宏编辑列表 392×305（C# 394×308），相对位置偏差 ≤3px。本机 53 个目标、579 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（84,974,592 B，2026-12-05 17:50:23）。§7 余项为 1px 阴影、空态 1px、hinting、C# 参照尺寸、非 Windows 字体、debug 构建、宏编辑列表高度 3px（数字框上下调节按钮由 T24 补齐）。

补充（2026-12-05，T24）：数字框由 `DragValue` 改为自绘 `NumericUpDown`。`field_style.rs` 新增 `Numeric` trait（`u16`/`u32`/`i32`/`f64`）、`NumField<T>` 与 `numeric_field`：Fluent 样式 32 高、右侧两个 34px 并排按钮、16×8 折线箭头、聚焦 2px `#0078d7`；`ClassicNum` 样式取 `ServersManagementWindow.axaml:110-222` 的 60×22、右侧 18px 列、`#e1e1e1` 列底、`#a0a0a0` 分隔线、8×4 三角 `#404040`、`#7a7a7a` 外框。值区为无框单行编辑，输入即时钳制，失焦后非法文本回退当前值，按钮点击按步进增减。接入字体设置字号、宏步骤延迟/睡眠与服务器窗口 6 个数字框调用点。实测字体对话框数字框 120×32、值区 52、按钮 34+33（C# 51、34+34）；步骤编辑 90 宽值区 21（C# 22）；TFTP 端口框 60×22、列 18。未取得当前版本 C# 服务器窗口截图，经典样式按 XAML 常量核对。本机 53 个目标、581 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（85,022,720 B，2026-12-05 18:27:58）。UI 修复报告 §7 删除数字框上下调节按钮一项，余项为 1px 阴影、空态 1px、hinting、C# 参照尺寸、非 Windows 字体、debug 构建与自绘箭头的抗锯齿差异；其中宏编辑列表高度 3px 已由 T26 修正。
补充（2026-12-05，T25）：数字框接入键盘 ↑/↓ 与鼠标滚轮调节。`numeric_field` 在值区聚焦时于 `TextEdit` 处理前用 `count_and_consume_key` 消费 ↑/↓，按 `step` 增减并钳制到 `[min,max]`，避免 `TextEdit` 把光标移到行首/行尾；指针悬停且未被其它图层遮挡时读取本帧 `Event::MouseWheel`，`Line`/`Page` 每事件一档，`Point`（触控板）按 40 点累计成档，处理后清空 `smooth_scroll_delta.y` 以免父级滚动区域重复响应。新增单测 `wheel_points_accumulate_to_whole_notches`。实测字体字号框 14.5→16→13.5→14.5→12.5，调节后光标仍在原字符位。本机 53 个目标、582 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（85,030,912 B，2026-12-05 18:58:39）。触控板 `Point` 路径仅由单测覆盖，未在真实触控板设备上采集截图。
补充（2026-12-05，T26）：宏编辑列表按 `MacroEditorWindow.axaml` 实测修正：列表与右列间距 10→7px、宽度预留 142→140、高度预留 46→43，列表外框由 392×305 改为 394×308（C# 同尺寸），底行下移 2px，按钮行 y 与 C# 偏差 ≤1px；客户区 558×400 对 C# 560×400，2px 来自 egui 窗口 1px 边框。同步更正报告 §7 关于 TCP 会话录制宏的表述：C# 串口、SSH、Telnet、TCP 与本地终端 tab 创建时均设置 `Terminal`，`CanToggleRecording` 与 Rust 的活动 tab 条件等价。本机 53 个目标、582 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（85,030,912 B，2026-12-05 22:29:38）。
补充（2026-12-07，T32）：网络扫描与端口扫描窗口按 C# 客户端像素坐标重排。`net_view.rs` 不再使用 `Frame::group` 与默认按钮：两个窗口的表单外框、八位组输入框 32×24、端口 IP 框、单选行、结果表/结果框与关闭按钮均按绝对坐标绘制，新增 accent `#1e95f4` 实心 `action_button`（白字、圆角 3、悬停 `#1a7fd4`、禁用 `#e6e6e6` 底与 `#f2f2f2` 内容）。网络扫描表头 26 高 `#eeeeee` 底，列宽按截图像素实测定为 130/161/61×7，分隔线只出现在表头中部 15px；单元格用 FA `f00c` 绿 / `f00d` 灰 / `f141` 灰，空结果不画占位文案。端口扫描 IP 框 260×32、范围框 64×32、单选圆 20px（选中态整圆 accent 加 8px 白点），结果框文本左内距 12、行高 14。`field_style.rs` 的单选项同步改为该选中态，宏步骤编辑一并生效。实测与 C# 客户区逐项比较：网络扫描分隔线 x=142/303/364/425/486/547/608/669，Start scan 476..572、停止 579..645、关闭 404..476（y=503..527）；端口扫描 IP 框 75..335、单选圆心 (34.5,80.5)/(160.5,80.5)、范围框 265/374、Start scan 623..719、关闭 374..446（y=443..467）、结果首行 y=181。本机 53 个目标、621 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（85,086,208 B，2026-12-07 10:26:12）。网络扫描空状态未截图（验收钩子打开窗口即开始扫描），字形与抗锯齿的 1–2px 差异见 UI 修复报告 §7 第 20 条。

补充（2026-12-07，T33）：移除会话确认框按 C# `ConfirmDialog` 重绘。新增 `confirm.rs`，`RemoveConfirm` 扩展为 title/question/name/detail/note，SSH/Telnet/TCP 取会话显示名与端点，串口用会话 id，名称与端点相同则省略端点，SSH/Telnet 且进程内密码缓存有值时追加备注；`ComtoolApp` 新增与 C# `PasswordCache` 等价的 `pw_cache`，在带密码的 SSH/Telnet 连接成功后写入，移除会话时清除。绘制改为 `egui::Area` 自绘 436 宽面板：1px `#b4b4b4` 外框、35px 标题栏（12px 标题、35×34 关闭叉、MDI `f05ad` 13px、悬停 `#e5e5e5`）、内容 16/14 边距与 6 行距、问句 13px、名称/端点/备注 12px、按钮 80×28 间距 8（Cancel `#cccccc`、Remove `#c42b1c` 白字、圆角 3），Enter/Esc 均取消。实测 C# 对照 436×172，Rust 无备注 436×172、带备注 436×194；标题、问句、名称、端点墨迹位置与 C# 相同，按钮填充边缘存在 ≤1px 抗锯齿差异。本机 53 个目标、626 项测试与 `clippy -D warnings` 全绿，VM 重建并部署（85,112,832 B，2026-12-07 10:56:43）。备注行未取得 C# 对照截图，残余差异见 UI 修复报告 §7 第 21 条。

## 4. 技术路线要点

### 4.1 Crate 架构扩展

```
comtool-rs/crates/
├── comtool-core      M1 ✓ 配置/凭据（新服务器/会话配置项在此扩展，extra 保留）
├── comtool-term      M1 ✓ 仿真/CJK/光栅 → M4 +搜索/语法高亮
├── comtool-zmodem    M2 ✓ 新建：Zmodem 协议（检测/收发/校验），对应 C# COMTool.Zmodem
├── comtool-sftp      M2 新建：SFTP 领域逻辑与传输引擎，对应 C# COMTool.Sftp
├── comtool-conn      M1 串口/SSH → M2 +Telnet/TCP/Local/SFTP 客户端
├── comtool-servers   M2 新建：TFTP/FTP/HTTP → M3 +SSH 服务端/Telnet/Cron/Iperf/NFS/VNC 占位
├── comtool-net       M3 新建：网络扫描/端口扫描
└── comtool-app       M1 ✓ UI → M2 SFTP 面板/会话统一/新建对话框 → M3 工具窗（服务器/扫描）→ M4 状态栏/宏/搜索/主题
```

### 4.2 库选型（许可约束：仅 MIT/Apache/BSD 系，仓库 LGPL-3.0）

| 功能 | 方案 | 备注 |
|---|---|---|
| TFTP 服务器 | 手写（UDP，协议简单）或 `tftp` crate | 选定后记入 LICENSES.md |
| FTP 服务器 | 手写或 `ftp` crate | 协议中等复杂度 |
| HTTP 服务器 | `tiny_http`（MIT） | 轻量静态文件服务 |
| SFTP 客户端 | `russh-sftp`（MIT） | 与 russh 同源，协议栈复用 |
| SSH 服务器 | `russh` 服务端模式 | M1 客户端已验证 russh 0.65 |
| Telnet 客/服务端 | 手写（TCP + IAC 协商） | 协议简单 |
| TCP 会话 | `tokio::net` | 已在依赖树 |
| Local terminal | Windows ConPTY / Linux PTY（`portable-pty` 或直调） | 平台分支 |
| Zmodem | 手写（Zmodem 协议 + CRC-32/XModem 校验） | 无现成 crate，参照 C# 实现 |
| 网络/端口扫描 | 手写（TCP connect / UDP ping） | 简单 |
| Iperf | 调用 `iperf3.exe -s`（同 C# 行为） | PATH 检测，缺失提示 |
| 系统监控 | `sysinfo`（MIT/Apache） | 跨平台 CPU/RAM/磁盘/网络 |
| 语法高亮 | 手写（终端网格 + 关键字规则移植） | 参照 MobaKeywordHighlighter.cs |

### 4.3 跨切面约束

- 配置兼容：所有新会话/服务器/宏/主题状态写入同一 config.json，字段命名沿用 C# JsonPropertyName，未知字段原样保留，两版可混用。
- 凭据：新会话类型密码走 DPAPI（Windows）/ 明文 0600（Linux），与 M1 `passwd_enc` 同机制。
- CJK：新 UI 文本沿用 M1 字体度量与对齐判据；终端新增内容（高亮/搜索）不得破坏 r77 对齐。
- 自检：每里程碑新增可 headless 运行的 selftest（沿用 `--selftest-*` 模式 + golden 比对）。
- 部署：VM 原生构建路线已跑通（M1.0，rsproxy 镜像 + vcvars64 + 预编译 .obj 免 NASM），后续里程碑沿用同一 deploy 脚本链。

## 5. 风险

| 风险 | 影响 | 缓解 |
|---|---|---|
| SFTP 浏览器体量大（C# SftpPaneViewModel 1036 行 + 4 个附属窗口） | M2 周期拉长 | 拆「列表/传输 → 查看器 → 权限/属性」三步各自可验收 |
| Local terminal 的 Windows ConPTY | 平台特定 bug | 先 Linux PTY 验证协议面，ConPTY 收尾 |
| russh 服务端模式 M1 未验证 | M3 SSH 服务器卡点 | 服务端排 M3 末，失败则降级为仅 SFTP-over-已有-隧道（评估后定） |
| 监控指标跨平台 API | Windows 专属系统调用 | `sysinfo` 统一抽象，VM 对照 C# 数值验收 |
| Cron/NFS/VNC 实用价值低 | 工作量占比 | 与 C# 一致：NFS/VNC 占位，Cron 仅「定时命令 + 日志」最小实现 |
| iperf3.exe 外部依赖 | 部署说明变复杂 | 同 C#：缺失时行内提示，不阻断其他服务器 |

## 6. 明确排除（C# v0.01 不具备，非对等范围）

- 录屏（C# 无此功能；M1 spec 中「录屏」为 MobaXterm 基线项，现以 C# v0.01 为对等基线，移出）
- sixel/kitty 图像协议（C# 源码无）
- SSH 隧道（C# 源码无独立功能，grep 命中均为数据通路描述性用词）
- 多窗口/多显示器（C# 为单窗口多 Tab + 工具独立窗）

## 7. 执行方式

每里程碑独立走：细化 spec → 实施计划（writing-plans）→ TDD 实施 → VM 构建 + 自检 + 实机验收 → 提交推送。

M1–M5 均已交付并同步至 `feature/rust-port`；M5 的 UI 原生修复与截图验收完成，自绘无边框标题栏已由 T15 关闭，最后两项非对等 P2（终端字体族设置菜单、`implicitCrInLf/implicitLfInCr` 行尾仿真）已由 T16 关闭，Windows 目标构建告警已由 T17 清理，侧栏串口过滤、输入框聚焦边框与终端菜单/对话框尺寸已由 T18 对齐，终端菜单配色与外框已由 T19 对齐，子菜单箭头由 T20 对齐，终端字体/重配置对话框的输入控件外观由 T21 对齐，其余窗口的输入控件外观由 T22 覆盖，宏编辑/步骤编辑内部布局由 T23 对齐，数字框上下调节按钮由 T24 补齐，键盘 ↑/↓ 与滚轮调节由 T25 补齐，宏编辑列表尺寸与底行位置由 T26 对齐，主窗口外壳由 T27 对齐：删除 C# 不具备的标签栏应用菜单与标签条右键菜单，rail 图标再次点击收起/展开侧栏，折叠态保留 40px 轨道并把内容列左距改为 8px，标签双击脱离为独立窗口、拖动换位、串口右键 “Reconnect now”、tooltip 与新建会话菜单图标均按 C# 源码实现。终端「终端显示」子菜单由 T28 接通：重置输出、清除回滚、设置标题、16px 滚动条开关、F11 全屏与只读终端；只读时键盘、文本与粘贴输入不下发，选择、复制、滚动与菜单保留；子菜单底色/边框与主菜单一致。终端输出录制、保存到文件与事件日志由 T29 接通：录制同一时刻只保留一个终端，保存写完整回滚文本，事件日志按 C# 的 2 MiB 轮转写入配置目录 `run.log`，对话框尾部读取 200 行。终端「特殊命令」子菜单由 T30 接通：SSH 经 RFC 4254 信号请求发送，串口执行 250 ms 硬件 Break，串口/TCP/Telnet 发送控制字节，本地终端全置灰；SSH Break 因 russh 0.65 无 RFC 4335 `break` 请求而置灰；派发失败写事件日志并弹出 440×190 错误框。RTF 复制由 T31 接通：选区逐格前景/背景色构造纯 ASCII 文档，Windows 直写 `CF_RTF` 与 `CF_UNICODETEXT`，非 Windows 或写入失败退回纯文本；打印把选区或整屏转录写入临时文件，后台线程启动 PowerShell + WinForms 系统打印对话框，结果写事件日志。网络扫描与端口扫描窗口由 T32 按 C# 客户端像素坐标重排，表单外框、输入框、单选行、结果区与关闭按钮逐项对齐，扫描动作按钮改为 accent 实心白字。移除会话确认框由 T33 按 C# `ConfirmDialog` 重绘：436 宽、自绘 35px 标题栏、问句/名称/端点/备注四段文案、80×28 的 Cancel/Remove 按钮，Enter/Esc 取消，SSH/Telnet 带进程内密码时显示删除备注。残余差异与未截图项见 UI 修复报告 §7。
