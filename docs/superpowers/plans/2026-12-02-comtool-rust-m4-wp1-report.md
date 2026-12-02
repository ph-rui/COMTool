# M4-WP1 远程监控实施回填

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3 远程监控、§7 偏离 10–12）。

**计划:** `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp1.md`。

## 提交

| 任务 | 提交 | 内容 |
|---|---|---|
| T1 | `0dbf55d` | `remoteMonitor` 配置模型（7 个显隐字段，未知键保留） |
| T2 | `7359af5` | `MON_*` 采集解析、CPU/网络差分、状态行格式 |
| T3 | `1f644c5` | 2 s 轮询引擎、连续失败 2 次停止、后台句柄 |
| T4 | `1b7305b` | SSH 一次性 exec 通道（独立 channel，5 s 超时） |
| T5 | `424dc09` | 监控状态机、活动标签启停、SFTP 底部开关与配置持久化 |
| T6 | `d9e6bc6` | 底部状态栏分段、CPU 迷你条、右键复制/保存/7 项显隐 |
| T7 | 本次提交 | VM 验收与回填 |

## 本机验证

- `cargo test --workspace`：44 个测试目标，427 项通过，0 失败。
- `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- 新增依赖：无。

## VM 构建（172.16.66.163，Server 2019）

- 命令（会话 1 之外的 SSH 会话）：
  `call D:\vsbt\VC\Auxiliary\Build\vcvars64.bat && set AWS_LC_SYS_PREBUILT_NASM=1 && cargo build -p comtool-app`
- 结果：构建成功，耗时 1 分 08 秒；`target\debug\comtool-app.exe` 80,742,400 字节，与部署到 `C:\Users\zhangrui\COMTool-Rust\comtool-app.exe` 的副本 `fc /b` 比对一致。
- 构建警告均来自既有 Windows 专用路径（`sftp.rs`、`smoke.rs`、`sftp_pick_*` 等），本 WP 新增代码未引入告警。
- 未终止 VM 上的 C# `COMTool.App.exe`，未操作 10.0.9.2。

## 验收环境

- 应用：`comtool-app.exe`（Rust，debug），会话 1，窗口 1920×1040。
- SSH 目标：本机 Linux `172.16.66.48:22`，用户 `zlgmcu`，私钥 `C:\Users\zhangrui\.ssh\id_rsa`。
- 会话配置 `monitor=true`；`COMTOOL_RS_DEMO_OPEN=ssh:zlgmcu@172.16.66.48:22` 打开会话，`COMTOOL_RS_DEMO_SFTP=1` 切到 SSH 浏览器页，使 SFTP 面板底部的 `远程监控` 开关可见。连接建立后按配置自动开始轮询，开关呈选中态。
- 采样：2 s 间隔，截图前等待 18 s（≥3 个周期）。首次 CPU 与网络采样没有差分基线，故首个快照不显示 CPU 百分比与上下行速率；第二个快照起显示。

## 数值对照

截图（`m4-wp1-monitor.png`）状态栏：`zhangrui2 | CPU 20% | RAM 4.69 GB / 15.61 GB | ↑18.03 Mb/s | ↓0.22 Mb/s | UP 15 days | /: 75% | /boot/efi: 1% | /media/sangfor/vdb: 90%`。

人工采样在本机 18:10:51 执行（截图时刻约 18:10:33，非同一瞬间）：

| 指标 | 状态栏 | 人工采样 | 判定 |
|---|---|---|---|
| 主机 | `zhangrui2` | `hostname` = `zhangrui2` | 一致 |
| CPU | 20% | `/proc/stat` 2 s 差分 23% | 同量级 |
| RAM | 4.69 GB / 15.61 GB | `MemTotal` 15,988 MiB（15.61 GiB）；`MemTotal-MemAvailable` 4,690 MiB（4.58 GiB） | 总量一致，已用量随采样时刻差 0.11 GB |
| 运行时间 | `15 days` | `uptime` = 15 days | 一致 |
| 分区 | `/` 75%、`/boot/efi` 1%、`/media/sangfor/vdb` 90%（红色警示） | `df -P` 同项 75%、1%、89% | 前两项一致；第三项因非同一瞬间差 1 个百分点 |
| 上传/下载 | ↑18.03 Mb/s、↓0.22 Mb/s | 未单独采样 | 速率为除 `lo` 外全部接口的相邻采样差分（C# 同口径）；截图时刻的 SFTP 目录列表与 VPN 流量会抬高瞬时值，不作单点对齐 |

复制文本与状态栏来自同一 `MonitorSnapshot`：状态栏在分段上加了 `CPU`/`RAM`/`UP` 等前缀，复制文本沿用 C# `MonitorSnapshot.Format`（`20%`、`4.69 GB / 15.61 GB`、`↑18.03Mb/s ↓0.22Mb/s`、`15 days`、`/: 75% …`，段间两个空格）。显隐开关与格式化由 `monitor_ui` 单元测试覆盖。

## 截图

1920×1080 合成图（主窗 + 子窗口 `PrintWindow`），保存为 `docs/superpowers/plans/assets/m4-wp1-monitor.png`。

| 文件 | 内容 | 大小 | SHA-256 |
|---|---|---|---|
| `m4-wp1-monitor.png` | 左侧 SFTP 面板及底部选中的 `远程监控` 开关；右侧 SSH 终端；底部状态栏七段（主机、CPU 迷你条、RAM、上传、下载、运行时间、三个分区，90% 分区红色） | 177,102 B | `11ac3f70d520a024d4e37b71accfd96c850411a6df072f6925d021de5892c2e8` |

## 行为说明与偏离

- **端口**：计划写「用 `ssh -p 2222` 建立 Rust 会话」。实测 VM 无 2222 监听（`netstat -ano` 无匹配），系统 OpenSSH 在 22；M3-WP7 的 2222 是应用自身的 SFTP-only 服务端，不能提供 `/proc`。验收改用 Linux 主机 `172.16.66.48:22`。
- **首次网络采样**：spec §3.1 规定首个快照速率为 `null`；C# `NetRate` 在无基线时返回 `(0,0)`，首帧显示 `↑0.00Mb/s ↓0.00Mb/s`。Rust 按 spec 隐藏首个速率，第二个快照起与 C# 一致。
- **保存文件名**：Rust 用 UTC（`default_monitor_file_name`），C# 用本地时间（spec 偏离 12）。Windows 保存走 `rfd` 原生另存为；其他平台弹出路径输入窗。
- **主题**：分段底色与边框暂用浅色 `#ffffff`/`#d0d0d0`、深色 `#2b2b2b`/`#3a3a3a` 常量，WP2 接入主题后改读 `theme.mon_seg_*`。
- **开关路径**：本次验收通过会话配置开启监控，等价于在 SFTP 面板按下 `远程监控`；开关按下后的配置写回与 `monitor` 字段保留由 `monitor_toggle_persists_and_preserves_extra` 覆盖。
- **高亮缓存**：与本 WP 无关，见 spec §7 偏离 10。
