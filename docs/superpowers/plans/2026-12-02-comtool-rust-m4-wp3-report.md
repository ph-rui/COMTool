# M4-WP3 语法高亮实施回填

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.4 语法高亮、§7 偏离 10）。

**计划:** `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp3.md`。

**背景:** C# 4.1.7 源码已丢失；4.1.8 为依据反编译产物重建并打补丁的版本。本报告中的 C# 行为对照以该重建源码（`COMTool.Zmodem/MobaKeywordHighlighter.cs`、`SyntaxHighlightRules`）与运行结果为准。

## 提交

| 任务 | 提交 | 内容 |
|---|---|---|
| T1 | `f62d324` | `terminal.syntaxHighlight` 配置模型（未知值回落 `default`，未知键保留） |
| T2 | `70b8ca7` | 六套高亮规则引擎（MobaXterm RGB 调色板，规则顺序与边界对齐 C#） |
| T3 | `a6e30d4` | 终端按可见行惰性着色、版本号缓存，只染默认前景字格 |
| T4 | `8090b8a` | `☰` 菜单「语法高亮」子菜单、Tab 接入、持久化、终端绘制接入 |
| T5 | `3210892` | PTY 字节流关键字着色器（8 条规则、SGR 状态跨块跟踪、尾部暂存 24 字符 / 15 ms 补发） |
| T6 | `622dedf` | 着色器接入 `TabZmodem`（仅普通文本着色，Zmodem 会话期间旁路）与 15 ms 补发调度 |
| T7 | `69c2208` `43e8295` `f9c0f0a` + 本次 | SGR 下划线渲染、comtool-term 测试依赖、验收脚本菜单坐标修正、VM 验收与回填 |

## 本机验证

- `cargo test --workspace`：41 个测试目标，470 项通过，0 失败（comtool-app 116 / comtool-conn 48 / comtool-core 47 / comtool-net 22 / comtool-servers 60 / comtool-sftp 47 / comtool-term 40 / comtool-zmodem 90）。
- `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- 新增依赖：`regex`（workspace 条目 1.13.2，MIT OR Apache-2.0），供 `comtool-zmodem` 字节流规则使用；`comtool-term` 行规则在 T2 已引入。

## VM 构建（172.16.66.163，Server 2019）

- 命令（SSH 会话，非交互桌面）：
  `call D:\vsbt\VC\Auxiliary\Build\vcvars64.bat && set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
- 结果：源码 SFTP 同步后构建两次均成功；下划线修复后的增量构建耗时 1 分 01 秒，`target\debug\comtool-app.exe` 复制至 `C:\Users\zhangrui\COMTool-Rust\`。
- 构建警告为既有 Windows 专用路径的 dead_code（`sftp.rs`、`smoke.rs`、`sftp_pick_*`、`set_pane_prompt` 等 6 项），本 WP 新增代码未引入告警。
- 未终止 VM 上的 C# `COMTool.App.exe`，未操作 10.0.9.2。

## 验收环境与步骤

- 应用：`comtool-app.exe`（Rust，debug），会话 1，窗口 1920×1040。
- SSH 目标：Linux `zlgmcu@172.16.66.48:22`，私钥 `C:\Users\zhangrui\.ssh\id_rsa`，经 `COMTOOL_RS_DEMO_OPEN` 自动打开。
- 初始配置：`skin=light`、`terminal.syntaxHighlight=error_warning`、`fontSize=14.5`、未知键 `terminal.future:true`、`unknownKey:1`，用于核对保存时的既有键与未知键保留。
- 阶段一（字节流关键字，error_warning 方案）：依次执行
  `ls /no/such/error`、`echo success connected allowed`、`echo warning unknown disabled`、
  `printf '\033[31merror\033[0m plain error\n'`、`printf 'erro' && sleep 0.4 && printf 'r\n'`、
  `echo https://example.com/ok`，截图。
- 阶段二～五：经 `☰ → 语法高亮` 子菜单依次切到 Unix shell、标准关键字、Cisco、SQL，各 `clear` 后输入代表行并截图；每次切换后读 `config.json` 核对 `syntaxHighlight`，并在 Unix 阶段核对 `fontSize`、`terminal.future`、`unknownKey`。
- 阶段六（重启保持）：停在 Unix shell 方案下关闭应用，以同一配置目录重启，核对方案与既有键。
- 自动化说明：VM 中文输入法会把 `SendKeys` 输入的字母当作组合串，文本用剪贴板粘贴（同 WP2）。

## 截图

1920×1080 合成图（主窗 `PrintWindow`），保存在 `docs/superpowers/plans/assets/`。

| 文件 | 内容 | 大小 | SHA-256 |
|---|---|---|---|
| `m4-wp3-keyword.png` | 字节流关键字（error_warning）：`error` 红、`success/connected/allowed` 绿、`warning/unknown/disabled` 黄；`printf` 显式 `\033[31m` 的 `error` 保持 ANSI 红（128,0,0），与关键字红（255,107,107）不同色，证明显式 ANSI 优先；`erro`+`r` 跨块拼接后整词着色；`https://example.com` 带下划线 | 172,706 B | `9713e5af133626a134b2de6722da09d40758bc2d57ad2067b0e12ff0adbf33df` |
| `m4-wp3-highlight.png` | Unix shell：`#` 注释整行绿、`echo`/`export` 青、`$HOME` 黄、`if`/`then`/`fi` 品红；`config.json` 已写 `unix_shell` | 149,305 B | `89ef846c45028bc75a483ed1e336a8fec6727dff25d398fcd2f0edc6368e702a` |
| `m4-wp3-standard.png` | 标准关键字：`null`/`none`/`localhost` 品红、时间戳黄、`notice/information/starting` 青、`ok` 绿 | 166,394 B | `63b2b0541c5bc02e935ae4338911dba04d45afab3e7cf9fd315bd550cefb944c` |
| `m4-wp3-cisco.png` | Cisco：`interface` 品红、`GigabitEthernet0/1` 黄、`ip address` 青、`description` 行整行绿、`shutdown` 红；`192.168.1.10` 呈品红为字节流着色器所染（见下），`255.255.255.0` 不染（C# 同规则） | 171,945 B | `81004fa24a30e0d6e271e989e4d985270ebb3713c72e1d61a1e68e25cb06cd7a` |
| `m4-wp3-sql.png` | SQL：`SELECT/FROM/WHERE/INSERT/INTO/VALUES` 青；`null` 呈品红为字节流着色器所染 | 148,906 B | `017953772564071c14ee98b6e5a8ce70bb94d632f679d81e27c643e6f7dd8d7f` |
| `m4-wp3-menu3.png` | `☰` 主菜单打开：Light/Dark theme、查找、语法高亮（带子菜单箭头）、About COMTool | 175,343 B | `ac0d6e99c438ca21e1cf15515212cdce991f5b3d9dc15c0612ae6b6b124faf30` |
| `m4-wp3-submenu3.png` | 「语法高亮」子菜单展开：默认、错误/警告/成功关键字、Unix shell 脚本、Cisco（网络配置）、SQL 语法、标准关键字，顺序与 C# 一致 | 183,969 B | `022f07ad85f9d45e73be4edd9253e443aa36b1008e194514a261ea64c0505b2d` |

## 行为说明与偏离

- **高亮缓存**：按 spec §7 偏离 10，Rust 不用 C# 的「水标记只染新行」，改为按可见行惰性计算 + 版本号缓存；方案切换与滚动后对可见行整体重算，`switching_scheme_recolors_existing_lines` 覆盖。
- **下划线渲染**：C# 对 URL 关键字输出 SGR 4/24；Rust 终端此前不跟踪 underline 标志，验收时发现 URL 无下划线，补了 `CellInfo`/`GlyphDraw` 的 `underline` 字段并在字形处画 1px 线（`69c2208`），未改动 16 色 ANSI 调色板。
- **显式 ANSI 优先**：前景或背景任一被远端显式设置时，整段文本不注入关键字 SGR（与 C# 一致）；验收中 `\033[31m` 的红（128,0,0）与关键字红（255,107,107）在截图中可区分。
- **着色分层**：字节流着色器注入的 SGR 使相应字格成为显式前景色，行方案着色只作用于默认前景字格，两层互不覆盖；因此 Cisco/SQL 截图中的 IP、`null` 呈字节流品红（255,124,214）而非方案黄，属预期叠加行为。
- **跨块暂存**：尾部最长 24 字符若为某短语前缀则暂存，`FLUSH_MS=15` 无后续输入时补发；短语表与 C# `PhraseStarters` 逐条一致（含 `not supported` 等多词短语）。含 `0x00` 的块与非法 UTF-8 块整块透传，不注入转义序列。
- **测试夹具**：`tabs.rs` 中原 `hello`/`hello world` 断言的文本尾部（`lo`/`d`）恰为短语前缀会被暂存，改用 `hello!`/`hello world!` 并在注释说明；hold 与补发由 `keyword.rs` 8 项测试与 `pump_rx_highlights_keywords_and_flushes_pending` 覆盖。
- **验收脚本菜单坐标**：`☰` 菜单行位置随布局在两种几何间漂移（主菜单「语法高亮」行 139/147，子菜单行距 19/23 px），首跑 standard/cisco/sql 三次未命中（日志 `WP3-FAIL scheme switch`）。`PickScheme` 改为候选集逐个尝试、每步读 `config.json` 校验，复跑六个方案全部命中；每次切换前的 config 校验日志见 `vm-wp3-log`。
- **字体排布**：截图中细字形（i/l/t）字距略松，为逐字格绘制的既有观感，WP1/WP2 截图同样存在，非本 WP 引入。

## 计划内未完成项

- 无。Task 1–7 全部完成；VM 上 5 个方案截图 + 2 张菜单截图齐备，方案切换、持久化、重启保持均通过。
