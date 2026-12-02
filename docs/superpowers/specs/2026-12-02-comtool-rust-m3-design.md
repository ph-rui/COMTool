# COMTool Rust 移植 M3 —— 网络诊断与服务器扩展

日期：2026-12-02。状态：方向已获批准（WP6 → WP7 → WP8 → WP9），本文件为 M3 实施 spec。
分支：`feature/rust-port`。
上位文档：`2026-11-30-comtool-rust-parity-roadmap.md`（M3 范围与验收线）、
`2026-11-30-comtool-rust-m1-design.md`（技术选型基线）。
C# 行为源：`avalonia/src/COMTool.Connections/NetworkScan/*`、
`avalonia/src/COMTool.Connections/Servers/*`、
`avalonia/src/COMTool.App/ViewModels/Tools/*`、
`avalonia/src/COMTool.Core/Config/ServerSettings.cs`。

## 1. 范围

M3 七项，按「真实引擎 / 占位」划分：

| # | 条目 | 状态 | 验收线 |
|---|---|---|---|
| 1 | 网络扫描仪（IP 段 → 存活主机 + 7 个服务端口） | 真实 | 192.168.x.x 段列出存活主机与开放端口 |
| 2 | 端口扫描仪（单 IP，已知端口 / 端口范围两模式） | 真实 | 172.16.66.48 的 1–1000 与独立工具结果一致 |
| 3 | Iperf 服务器（子进程 `iperf3 -s -p PORT`） | 真实 | 对端 `iperf3 -c <VM-IP>` 出吞吐 |
| 4 | SSH/SFTP 服务器（russh 服务端，仅 SFTP 子系统） | 真实 | `sftp` 客户端连入可列目录、上传下载 |
| 5 | Telnet 服务器（回显 + 逐行日志） | 真实 | telnet 客户端连入可交互 |
| 6 | Cron 服务器（5 段表达式 + 每分钟执行） | 真实 | 任务按时执行，日志可见 |
| 7 | NFS / VNC 行 | 占位 | 启动后输出「暂未实现」，行保持未运行 |

不做：远程监控（路线图归 M4）、工具栏图标（Rust 版无 FontAwesome，见 §7 偏离 1）。

## 2. 现状与差距

Rust 侧已有：

- `comtool-servers`：TFTP / FTP / HTTP 三个真实引擎，`ServerHost` trait、`LogQueue`、
  `start()` 同步绑定端口失败即返回错误、`stop()` 置停止标志（`crates/comtool-servers/src/lib.rs`）。
- `comtool-app::servers_ui`：9 行固定条目、`ServerKind` 枚举、根目录解析、
  启动/停止、运行时限倒计时、日志 500 行截断；`placeholder_message()` 对
  SSH/Telnet/Cron/Iperf 返回「暂未实现（M3）」。
- `comtool-app::servers_view`：独立 viewport 窗口、三个已实现面板、底部「确定」。
- 侧栏工具页只有「网络服务器」一个按钮（`crates/comtool-app/src/sidebar.rs:346`）。

差距：

1. 无扫描器相关代码，无扫描窗口。
2. 四个服务器引擎与两个占位行仍是占位文案。
3. `servers` 配置段只显式建模 `http/tftp/ftp`，`ssh/telnet/nfs/vnc/cron/iperf`
   经 `extra` 原样透传，UI 无法编辑，也无法读取默认值；扫描设置
   `networkScan`/`portScan` 同样只在 `extra` 中透传。

## 3. 技术选型

| 能力 | 方案 | 依赖 | 理由 |
|---|---|---|---|
| TCP 连接扫描 | tokio `TcpStream::connect` + 300 ms 超时 | 已有 | 与 C# 同为 connect 探测，无原始套接字、无需管理员权限 |
| ICMP 存活探测 | Windows 直接 FFI `IcmpSendEcho`（iphlpapi） | 无 | 与 C# `Ping` 同类 API，非管理员可用；仓库已有裸 `extern "system"` 先例（`cred.rs`、`sftp.rs`） |
| 反向 DNS | `dns-lookup` 2.x（MIT/Apache-2.0） | 新增 1 个 | `std` 无反查；该库在 Windows 走 `GetNameInfoW`、Unix 走 `getnameinfo` |
| NetBIOS 名称 | 自写 NBSTAT（UDP 137）报文 | 无 | 报文格式固定，单测可覆盖；不引协议库 |
| SSH 服务端 | `russh 0.65` server 模块 | 已有 | 与客户端同版本，`Server`/`Handler` trait 直接可用 |
| SFTP 服务端 | `russh-sftp 4.0` `server::Handler` | 已有 | 库自带 v3 协议编解码，不必手写报文 |
| Telnet 服务端 | `std::net::TcpListener` + 线程 | 无 | C# 也是裸 TCP 回显 |
| Cron | 自写 5 段解析 + 250 ms 轮询 + `std::process::Command` | 无 | 表达式语义照 C#，子进程经系统 shell |
| Iperf | 子进程，复用 `iperf3.exe` + `cygwin1.dll` | 无 | 与 C# 同一份二进制；不重写 iperf3 协议 |
| 扫描窗口 | egui 独立 viewport | 已有 | 与服务器管理、SFTP 查看器同口径 |

新依赖只有 `dns-lookup`，其余均已在 workspace 内。许可证核查：
`dns-lookup` 为 MIT/Apache-2.0；`iperf3` 为 BSD-3-Clause（`avalonia/third_party/iperf3/LICENSE`）；
`cygwin1.dll` 为 Cygwin 运行时，分发条款与 C# 版现状相同（见 §7 偏离 5）。

## 4. 架构与文件边界

```
comtool-rs/crates/
├── comtool-net/                 新增
│   ├── src/targets.rs           IP / 五段输入 / 端口范围解析与校验
│   ├── src/services.rs          7 个服务列 + 35 项已知端口表
│   ├── src/scanner.rs           /24 主机扫描（并发、超时、增量回调、取消）
│   ├── src/portscan.rs          单主机已知端口 / 范围扫描
│   └── src/netbios.rs           NBSTAT 查询与名称规范化
├── comtool-servers/
│   ├── src/ssh.rs               SSH/SFTP 服务端宿主
│   ├── src/telnet.rs            Telnet 回显服务端
│   ├── src/cron.rs              表达式解析 + 调度 + 命令执行
│   ├── src/iperf.rs             二进制查找 + 子进程 + 输出转发
│   └── src/stub.rs              NFS/VNC 占位宿主
├── comtool-core/src/config.rs   servers 六段 + networkScan/portScan 显式建模
└── comtool-app/
    ├── src/net_ui.rs            两个扫描窗口的状态机（headless 可测）
    ├── src/net_view.rs          两个扫描窗口的 egui 绘制
    ├── src/servers_ui.rs        新引擎接线、行状态、占位行
    ├── src/servers_view.rs      六个新面板（SSH/Telnet/Cron/Iperf + NFS/VNC 占位说明）
    └── src/sidebar.rs           工具页三项
```

线程模型沿用现有服务器：引擎线程自持 `LogQueue`，UI 每帧 `drain()` 加时间戳。
扫描器同样在后台线程运行，进度与结果经 `mpsc` 回 UI；取消用 `AtomicBool`。

## 5. 行为规格

### 5.1 网络扫描（NET-05）

参数（照 C# `NetworkScanner.cs:60-81`）：并发 256 台主机、探测超时 300 ms、
反向 DNS 超时 6000 ms、NetBIOS 超时 300 ms、无重试。

- 输入：五段数字，前三段 0–255，末段起止 0–255（允许 `.0`/`.255`，不做网段/广播地址剔除）；
  UI 默认 `192.168.1.1` → `254`；不自动探测本机网段，不支持 CIDR。
- 解析：各段 trim 后按十进制非负整数解析；任一非法用同一文案
  `IP 地址段无效（须为 0~255 的整数）`；结束值小于起始值用
  `范围结束值不能小于起始值`。
- 探测：每台主机同时发起 1 个 ICMP ping 与 7 个 TCP 连接（22/3389/5900/21/23/513/80，均 300 ms）。
  任一成功即视为存活。首个成功信号立即上报一次「已发现」，携带当时的已开放端口快照；
  ping 无回复且无端口连通则判为不存活。
- 并发：256 个主机任务在 tokio 运行时内并发，TCP 走异步连接，ping 走阻塞池。
- 增量显示：主机行按发现顺序插入（不排序）；已确认端口显示开放，其余显示
  `…`（C# 为灰色省略号图标）；扫描结束用引擎返回的排序列表补齐缺失行并定格。
- 名称解析：仅对存活主机，且在其全部探测结束后做。先反向 DNS；结果为空或与 IP 相同
  则无名称；`X.local`（X 为 1–15 个不含点的字符）剥为 `X`。仍为空则查 NetBIOS
  NBSTAT（UDP 137，事务 ID 随机并与响应比对，QR 位与 rcode 校验，忽略组名
  `flags & 0x8000`，优先后缀 `0x00`，其次 `0x20`，结果转小写）。
- 状态文案（照 C#）：`扫描中… {done}/{total}`、完成
  `完成：发现 {n} 台在线设备`、停止 `已停止（已发现 {n} 台）`；
  输入非法时只显示错误，不清空已有结果。
- 停止：保留已发现行；关闭窗口取消扫描并保存设置；停止后到达的回调丢弃。
- 结果列：9 列 IP 地址 / 名称 / SSH / RDP / VNC / FTP / Telnet / Rlogin / HTTP，
  列宽 120/160/60×7；不做主机详情面板、不做选中/复制/打开会话（C# 无此功能）。

### 5.2 端口扫描（NET-06）

- 窗口标题照 C# 为 `网络扫描`（C# 原文如此）。
- 输入：严格点分 IPv4 单框（拒绝 2/3 段、32 位整数形式、IPv6）；
  空值 `IP 地址不能为空`，其他非法 `IP 地址无效（仅支持 IPv4 点分十进制）`。
- 模式：`仅扫描已知端口`（默认，35 项）/ `扫描端口范围`（1–65535）。
  范围校验文案：`起始端口无效（须为 1~65535 的整数）`、
  `结束端口无效（须为 1~65535 的整数）`、`起始端口不能大于结束端口`。
- 已知端口表 35 项（`NetworkServices.cs:39-85`）逐项照抄，含下列易被“纠正”的项：
  2375 名为 `rtsp`、8008 为 `blackberry`、6000 为 `x11 :0`、8888 为 `http-persistent`、
  11211 为 `memcache`。单元测试逐项锁定。
- 扫描：每端口一次 300 ms TCP 连接，并发 256；进度仅在
  `total <= 64`、`done == total` 或 `done % 512 == 0` 时上报（照 C#）。
- 文案：进度 `正在扫描 {ip}：{done}/{total}`（全角冒号）；完成
  `扫描完成：发现 {n} 个开放端口` 或 `扫描完成：未发现开放端口`；
  停止 `扫描已停止`。结果行 `- Port #{port} ({name}): listening`，
  未知端口省略 `({name})`，按端口升序。
- 停止 / 关窗终止扫描；模式本身不持久化（每次打开回到已知端口模式）。

### 5.3 扫描设置持久化

顶层新增两段，字段均为字符串原样保存（`"001"` 往返不变）：

```json
"networkScan": { "octet1": "192", "octet2": "168", "octet3": "1", "from": "1", "to": "254" },
"portScan":    { "ip": "127.0.0.1", "from": "1", "to": "65535" }
```

- 网络扫描：打开时仅当五个值都能解析才恢复；Start scan 与关窗时，仅当能解析且
  与已存值不同才写入。非法编辑不覆盖旧值。
- 端口扫描：打开时仅当已存 IP 合法才恢复，起止端口须都在 1–65535 且起 ≤ 止；
  Start 与关窗时逐字段校验后写入，非法字段保留旧值。


### 5.4 SSH/SFTP 服务器

- 根目录：配置非空用配置值，空则当前用户主目录；启动前 `Directory::exists` 检查，
  不存在时日志 `根目录不存在：{root}` 且不启动。
- 认证：只开 password 方法；用户名与当前系统用户比较（忽略大小写），**密码任意**。
- 主机密钥：每次启动新生成 Ed25519，不持久化；日志记录指纹。
- 通道策略：每条连接只服务第一个 channel；只接受 `subsystem = sftp`，
  shell / exec / pty 一律拒绝并关闭通道。
- SFTP 根为虚拟 `/`，客户端绝对路径映射到根下；拒绝 `..` 逃逸与 NUL。
- 日志照 C#：`SSH/SFTP server started on port {port}`、`host key SHA256:{fp}`、
  `connect e.g.: sftp -o StrictHostKeyChecking=no {user}@<ip> (any password)`、
  `client authenticated as '{user}'`、`sftp session ended`、`SSH/SFTP server stopped`。

### 5.5 Telnet 服务器

- 无认证、无提示（C# 配置里的密码/提示未被消费，Rust 同）。
- 原样回显收到的每个字节，包括 IAC；不回应协商。
- 行日志：`0xFF` 跳过后继一个字节；`\r`/`\n` 结束一行并 `TrimEnd(' ')`，
  空行不记录；可打印 ASCII 累积，超过 200 字符静默丢弃；
  其他字节（控制符、非 ASCII）清空当前行——照 C# 原样保留。
- 日志 `Client {ip} connected` / `disconnected`、`Telnet server started on port {port}`、
  `Telnet server stopped`；端口取实际绑定值（允许 0 端口）。

### 5.6 Cron 服务器

- 表达式：恰好 5 段（分 时 日 月 周），支持 `*`、`N`、`A-B`、`*/N`、`A-B/N`、
  `N/N`（= N..max）、逗号列表；周 0 = 周日。
- 错误文案照抄：`cron 表达式必须是 5 段（分 时 日 月 周）`、`cron 字段存在空项`、
  `cron 步长非法: {part}`、`cron 范围非法: {part}`、`cron 项非法: {part}`、
  `cron 值超出 {min}-{max}: {part}`。
- 语义照 C#：日与周同时受限时取 **AND**（非 POSIX 的 OR）；`N/N` 表示 N..max；
  制表符不作分隔符。
- 调度：250 ms 轮询，`second == 0` 且该分钟未跑过且表达式匹配且无正在执行的命令。
- 执行：Windows `cmd.exe /c {command}`，其余 `/bin/sh -c {command}`；stdout/stderr
  并发读完，各自 trim 后整段作一行；日志 `[cron] 执行: {command}`、
  `[cron] {stdout}`、`[cron][err] {stderr}`、`[cron] 结束 (exit {code})`。
- 启动：表达式非法 → 日志 `Cron 表达式无效：{err}`，行保持停止；
  命令为空 → 仍启动并日志 `执行命令为空，Cron 服务器已就绪但不会执行任务`。
- 停止：杀进程树（Windows `taskkill /PID {pid} /T /F`），不等命令任务，
  日志 `Cron server stopped`。
- 自启：`startWithApp` 为真时应用启动后自动拉起；服务器管理窗口打开时若已在运行，
  接管该宿主（不重复启动），停止时解绑。

### 5.7 Iperf 服务器

- 二进制查找顺序：`BinaryOverride`（测试用）→ 程序目录 `iperf3.exe` / `iperf.exe`
  → `PATH`；Windows 上若随包资源存在，先释放到 `<exe目录>/iperf3/` 再使用。
- 缺失时日志照抄：`未找到 iperf3 / iperf：请确认程序目录里随包捆绑的 iperf3 可用，或安装 iperf3 并加入 PATH，再启动本服务器`，行保持停止。
- 参数只有 `-s -p {port}`；逐行转发 stdout/stderr。
- 启动日志 `iperf 已启动: {file} -s -p {port}`；意外退出 `iperf 意外退出 (exit {code})`；
  停止杀进程树并日志 `iperf 已停止`。
- 端口默认 5201，配置可改，面板无端口字段（照 C#）。

### 5.8 NFS / VNC 占位

- 文案与现有 `placeholder_message()` 一致（已与 C# 逐字核对）；启动只写一行日志，
  行保持未运行，`▶` 仍可再次点击。

### 5.9 服务器管理窗口

- 新增 SSH / Telnet / NFS / VNC / Cron / Iperf 六个面板，字段与文案照 C#：
  SSH 说明文字 + 端口 + 运行时限；Telnet 说明 + 端口 + 密码 + 连接前提示；
  NFS 标题 `NFS 服务器设置 (实验性)`，无端口/根目录字段；VNC 密码 / 端口 /
  HTTP 端口 + 本机地址说明；Cron 自启 / 表达式 / 命令；Iperf 标题
  `IPERF 服务器设置`，无端口字段。
- 保存时机照 C#：启动不抛异常即保存；关闭窗口保存；编辑字段本身不保存。
- 关闭窗口不停服务；退出应用时停止全部（含 Cron 自启宿主）。

### 5.10 工具页

侧栏工具页改为三项：`网络服务器`、`网络扫描仪`、`端口扫描仪`。后两项各开一个
独立 viewport，重复点击只激活已有窗口；关闭主窗口时一并关闭。

## 6. WP 拆分

| WP | 内容 | 验收 |
|---|---|---|
| WP6 | `comtool-net`（解析、服务表、扫描器、NetBIOS）+ 两个扫描窗口 + 工具页三项 | 本机回环与局域网段扫描；172.16.66.48 1–1000 与独立工具一致 |
| WP7 | SSH/SFTP 服务端 + Telnet 服务端 + 对应面板与配置显式建模 | OpenSSH `sftp` 连入列目录/上传/下载；telnet 回显与行日志 |
| WP8 | Cron（解析/调度/执行/自启）+ Iperf（查找/子进程/进程树停止）+ NFS/VNC 占位行 | 定时任务按时执行；`iperf3 -c` 出吞吐；占位文案一致 |
| WP9 | VM 端到端、截图、文档回填、推送 | M3 全部验收线 |

每个 WP 自带单测与 VM 实机验证，不以「编译通过」作为完成标准。

## 7. 偏离与限制

1. **工具栏图标**：Rust 版无 FontAwesome，工具页用文字按钮（M2 已登记，延续）。
2. **C# 同参对比**：C# 实例运行在 10.0.9.2（禁止操作）与 VM 已锁定会话中，无法自动
   驱动其 UI 做同参对比。M3 改为与独立工具（`ss -ltn`、Python 连接探测、nmap）比对，
   并把两边参数写入文档；差异逐条说明。
3. **端口占用**：VM 的 22 被系统 sshd 占用，SSH 服务器验收改用 2222；Telnet 用 2323；
   Iperf 用 5201。默认端口仍写配置值，不因验收改动默认。
4. **防火墙**：VM 入站默认拦截，验收前用 `netsh advfirewall` 放行 2222/2323/5201，
   验收后恢复；记录在 WP9 回填。
5. **iperf3 二进制**：与 C# 版同一份 Windows 构建（含 `cygwin1.dll`），许可证记录在
   `avalonia/third_party/iperf3/LICENSE`；Rust 包内新增副本，打包脚本一并分发。
6. **SFTP 服务端实现**：C# 用 CC0 的 `Universal.Common.Ssh.Server`；Rust 用
   `russh-sftp` 的服务端 Handler，协议能力以该库为准（v3、READDIR ≤100 条、
   不实现 symlink/readlink），文档逐项列明支持范围。
7. **NetBIOS 超时**：C# 300 ms；Rust 同值。反查失败保持空名称，不显示 `?`。
8. **扫描增量**：C# 首个存活信号即插入行；Rust 同。名称列在解析完成前显示空，
   不显示 `…`（C# 的省略号是绑定占位，最终会覆盖）。
9. **ICMP 实现**：Windows 直接用 `IcmpSendEcho`，与 C# `Ping` 同源、无需管理员；
   Unix 为开发/测试平台，退化为调用系统 `ping` 命令并只看退出码（正式验收在 Windows）。
10. **扫描窗口无详情面板**：C# 网络扫描与端口扫描都没有选中、复制、打开会话等交互，
    Rust 不新增。
11. **扫描进度节流**：C# 端口扫描在 `total > 64` 时每 512 个端口才上报一次；
    Rust 照此实现，避免 UI 每端口重绘。

## 8. 测试口径

单元（本机 Linux + VM Windows 均跑）：

- `targets`：五段解析（`001` 可用、`+1`/`0x10` 拒绝）、非法值共用文案、起止倒置、
  严格 IPv4（拒绝 `1.2.3`、`1.2.3.4.5`、`fe80::1`）、端口范围校验。
- `services`：7 个服务列顺序与端口、35 项已知端口表逐项断言（含 §5.2 列的易改项）。
- `netbios`：NBSTAT 请求编码、真实响应样例解码、组名忽略、错误事务 ID 丢弃、超时。
- `scanner` / `portscan`：回环监听口扫描、关闭端口不上报、取消后零回调、
  增量回调顺序、名称规范化、进度节流。
- `cron`：移植 C# 18 条表达式用例 + 6 条错误文案断言 + AND 语义 + `N/N` 语义。
- `telnet`：回显、IAC 跳过、CRLF 只记一行、非 ASCII 清行、200 字符丢弃。
- `iperf`：查找顺序、缺失文案、参数拼装（不真起进程）。
- `config`：`networkScan`/`portScan` 与六个服务器段的 JSON 往返、缺段默认值、
  未知键保留、C# 4 空格文件读回、写盘不丢其他段。
- `net_ui` / `servers_ui`：状态机、进度文本、保存时机、三格自动跳转
  （仅聚焦且恰为三位合法数字）、占位行。

集成（VM）：

- Rust SSH 服务端 + `comtool-conn` SFTP 客户端回环：列目录、上传、下载、错误用户名拒绝。
- Telnet 回显与逐行日志、并发两个客户端。
- Cron 执行 `cmd /c echo` 并捕获输出；非法表达式不启动；停止杀进程树。
- Iperf：Linux `iperf3 -c 172.16.66.163 -p 5201` 10 秒吞吐。
- 扫描：VM 本机回环 1–1000 + 局域网段；与 `ss -ltn`、Python 探测结果比对。

## 9. 里程碑

WP6 → WP7 → WP8 → WP9。WP9 结束条件：七项验收线全部有实测记录或书面偏离，
截图齐全，计划文档回填，`feature/rust-port` 推送。
