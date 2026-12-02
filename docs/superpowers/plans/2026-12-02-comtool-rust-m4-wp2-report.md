# M4-WP2 查找、主题与关于实施回填

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.2、§3.3、§3.6、§7）。

**计划:** `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp2.md`。

**背景:** C# 4.1.7 源码已丢失；4.1.8 为依据反编译产物重建并打补丁的版本。本报告中的 C# 行为对照以该重建源码和运行结果为准。

## 提交

| 任务 | 提交 | 内容 |
|---|---|---|
| T1 | `913fdd4` | 终端跨回滚查找索引与定位（大小写不敏感、按行、CJK 列宽） |
| T2 | `78cb1e5` | 明暗主题结构与 egui `Visuals` 映射 |
| T3 | `7a899e2` | 标签栏 `☰` 应用菜单、右键菜单、主题切换与持久化 |
| T4 | `5ab258a` | 查找状态机、底部查找条、命中高亮，`Ctrl+Shift+F` 接入 |
| T5 | `721a796` | About COMTool 对话框 |
| T6 | `9eb89ab` | 标签栏、侧栏轨道、SFTP 面板、工具窗口与监控分段接入主题 |
| T7 | 本次提交 | Esc 焦点修正、VM 验收与回填 |

## 本机验证

- `cargo test --workspace`：44 个测试目标，440 项通过，0 失败。
- `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- 新增依赖：无。

## VM 构建（172.16.66.163，Server 2019）

- 命令（SSH 会话，非交互桌面）：
  `call D:\vsbt\VC\Auxiliary\Build\vcvars64.bat && set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
- 首次构建 24.20 s；Esc 修正后增量构建 16.80 s，均成功。
- 警告均为既有 Windows 专用路径（`sftp.rs`、`smoke.rs`、`sftp_pick_*` 等）；本 WP 新增代码未引入警告。
- 未终止 VM 上的 C# `COMTool.App.exe`，未操作 10.0.9.2。

## 验收环境与步骤

- 应用：`comtool-app.exe`（Rust，debug），会话 1，窗口位置 (0,0)，尺寸 1920×1040。
- SSH 目标：Linux `zlgmcu@172.16.66.48:22`，私钥 `C:\Users\zhangrui\.ssh\id_rsa`。
- 初始配置 `skin=light`，并写入未知键 `unknownKey:1`，用于检查保存时的未知字段保留。
- 阶段一（查找）：连接 SSH 后，在终端执行 `echo root root root`，按 `Ctrl+Shift+F` 打开查找条并输入 `root`。计数 `1/6`，全部 6 处命中着色，当前命中橙色，其余浅黄。
- 阶段二（Esc 与主题）：按 `Esc` 关闭查找条，再执行 `echo find-closed`，确认终端恢复输入；随后经 `☰` → `Dark theme` 切换主题，截屏后读取 `config.json`，得到 `skin=dark`、`unknownKey=1`。
- 阶段三（重启与关于）：关闭并重启应用，配置仍为深色（截图背景与窗口均为深色），经 `☰` → `About COMTool` 打开对话框。
- 自动化说明：VM 中文输入法会把 `SendKeys` 输入的字母当作组合串，验收改用剪贴板粘贴输入文本；`Ctrl+Shift+F` 与 `Esc` 用 `keybd_event` 发送。该差异只影响验收脚本，不涉及应用逻辑。

## 截图

1920×1080 合成图（主窗与子窗口 `PrintWindow`）。

| 文件 | 内容 | 大小 | SHA-256 |
|---|---|---|---|
| `m4-wp2-find.png` | 查找条：查询 `root`，计数 `1/6`，6 处命中高亮，当前命中橙色；左侧 SFTP 面板与底部 `远程监控` 开关可见；标签栏为校准后的浅色配色（选中标签深灰底白字） | 182,890 B | `d84dbd5aa423fe6c5deadc2b265113f3744910625684de26ea5c2fd192de6cf4` |
| `m4-wp2-dark.png` | 深色主题整窗：标签栏 `#2b2b2b`、侧栏轨道、SFTP 列表与状态栏均为深色；终端 ANSI 前景色未改；终端已执行 `echo find-closed`，证明 Esc 关闭查找条后输入恢复 | 182,880 B | `c5e7fa6ae7d5b4864827c245cc797fcb0c39b643771d8c6208fece1ba43dbb0d` |
| `m4-wp2-about.png` | 重启后的深色界面与 About COMTool：标题、`v0.01`、三行简介、配置路径、许可证与捐赠说明、5 个链接、右下 `OK`；对话框居中 | 74,034 B | `814a65057f70fdff47494c8915b4071202283e5ce8cc5be2ba95161499a137f5` |

## 行为说明与偏离

- **Esc 关闭**：egui 0.37 在每帧开始时对无修饰 `Escape` 清除键盘焦点（`memory/mod.rs`），因此不能以 `response.has_focus()` 作为关闭前提。实现改为查找条打开期间 Esc 一律关闭；查找条关闭后不再拦截终端按键。已用截图中的 `echo find-closed` 验证。
- **主题色来源**：侧栏轨道选中色按 C# `ThemeLight.axaml` 的 `#ffffff`、`ThemeDark.axaml` 的 `#3a3a3a` 取值，未采用计划中的 `#0f88eb`；其余关键色与主题资源一致。终端 16 色 ANSI 调色板不变（与 C# 相同）。
- **标签配色**：M4 收尾时按 C# `Tab*Brush` 校准（`02d5f7a`）。浅色未选中 `#ffffff`、`#b4b4b4` 边，选中为 `#4d4d4d→#1f1f1f` 竖向渐变加白字；深色标签条与未选中 `#2b2b2b`、`#404040` 边，选中 `#0f88eb` 加白字。egui `Button` 只支持纯色填充，浅色选中底色取渐变中点 `#363636`，属近似。WP1、WP3 的截图保留各自里程碑时点，未随本次校准重拍。
- **深色命中色**：浅色主题命中为 `#fff3b0` / 当前 `#ffb74d`；深色主题改用 `#5c4b00` / `#b35c00`，避免浅黄底在深色终端上过亮。终端原有 ANSI 色不受影响。
- **主题覆盖范围**：按 spec §7 偏离 4，只映射关键界面资源到 egui `Visuals` 与显式色字段，未逐键复刻全部 C# 资源；对话框与工具窗口底色继承同一 `Visuals`。宏页与语法高亮子菜单分别在 WP5、WP3 接入本菜单。
- **About 窗口**：用 egui `Window` 绘制，外观为应用内浮动窗口，不是 C# 的原生模态对话框；文案、链接、配置路径与 `OK` 位置对齐 C#。验收截图在重启后未自动打开会话，背景为欢迎页，不影响对话框内容。M4 评审后补入透明 `egui::Modal` 背景层并将窗口居中锚定（`d201cea`），Open 期间键盘输入不再落到终端，外观与坐标不变。
- **查找范围**：命中为按行、大小写不敏感、跨回滚；不跨行拼接。上限 `MAX_SEARCH_HITS = 10_000`，超过时计数追加 `+`。
