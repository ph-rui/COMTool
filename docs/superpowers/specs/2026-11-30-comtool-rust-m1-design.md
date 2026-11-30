# COMTool Rust 重写 — 第一阶段（M1：终端核心）设计

日期：2026-11-30。状态：待评审。分支：`feature/rust-port`（自 `feature/avalonia-test-gate` HEAD 分出）。

## 0. 背景与目标

**终局目标**（用户已确认）：用 Rust 全量重写 COMTool，功能对等 C# Avalonia 版（MobaXterm 22.1 对等）。本 spec 只覆盖 **M1：终端核心可用**。M2/M3 范围见 §8，不在本轮。

**为什么要重写**（事实记录）：

- C# 版终端渲染层 `Iciclecreek.Avalonia.Terminal` 4.1.7 源码在所有机器上已丢失，4.1.8 为反编译重建 + 补丁（见 PLAN §67.12）。每次修复需「反编译源码改 → pack → 替换本机与 VM 两处 NuGet 缓存」，r67.12 CJK 对齐一项共 10 轮部署（r67.12…r77）。
- XTerm.NET 3.0.0（nuget 官方包）不可改，`BufferLine.Cache` 行缓存机制由库内控制，C# 侧只能在外围打补丁。
- 用户 2026-11-30 决定：Rust 全量重写、一步到位全量对等为终局、先实现 M1。

**M1 范围（已确认）**：串口 + SSH 终端、终端仿真、CJK 对齐达标、基本多 tab。

**M1 验收标准（exit criteria）**：

1. Windows（用户 Sangfor VDI）单文件 exe：串口（含 COM2xx 高编号口）与 SSH 连接可用；rk3588 上 `top`/`htop`/`vim` 全屏、色彩、光标、回滚、窗口 resize 全部正常。
2. CJK 垂直对齐达到已验证基线（§6），raw4 真实字节流回放自检全行通过、零原生位行。
3. 多 tab：打开/关闭/切换，切走再切回状态保留（含回滚历史）。
4. 直接读取现有 `config.json`（`%APPDATA%\COMTool-Avalonia\config.json`）中的 `serialSessions`/`sshSessions`，`passwd_enc` 用 DPAPI 解密，用户现有会话零迁移可用。
5. Linux 冒烟通过（SSH 到本机；串口用 loopback 设备）。
6. C# 线零回归：C# 代码不动，两版并存，可共用同一份 config.json。

**非目标（M2+）**：SFTP、Zmodem、Telnet/TCP/UDP、网络扫描、远程监控、录屏、宏/脚本、语法高亮、终端内搜索、主题切换、sixel/kitty 图像协议、远程监控状态栏。

## 1. 技术选型（结论 + 依据）

| 层 | 选择 | 依据 / 否决项 |
|---|---|---|
| 终端仿真 | `alacritty_terminal` 0.26（Apache-2.0） | Alacritty/Zed 同源，VTE 级解析器 + 网格 + 回滚，75 万下载/月、179 个下游。它只管仿真不管窗口/标签——标签、面板归 app 层，分工正好。否决：自研 ANSI 解析（最大正确性风险）；portable-pty（只是 pty 桥，无仿真） |
| UI 框架 | **egui / eframe**（MIT，约 1300 万下载） | 生态共识定位即「开发者工具/诊断面板」，COMTool 正是此类；即时模式迭代最快；逐格绘制可控（§3.2）。iced（MIT，Elm 架构，产品感更好）为备选，开发节奏慢、自绘控件要啃其渲染管线。slint 因 GPL/商业双许可与本项目 LGPL-3.0 冲突，排除。Tauri 需 Web 前端栈，非纯 Rust 路线，排除 |
| 终端渲染 | eframe/wgpu 自绘终端控件（逐格 glyph） | 不嵌入 Alacritty 二进制本体（它不是可嵌库）。先例：egui-terminal 等 crate 已验证「egui 逐格画终端」可行。否决 Skia 系（那是 C# 线的问题源之一） |
| 字体/CJK | `fontdb` + `ab_glyph`（TTC 支持） | `fontdb` 枚举系统字体（Windows: Consolas + Microsoft YaHei UI；Linux: Noto Sans Mono CJK）；`ab_glyph::Glyph::hbbh()` 给字形 ink 包围盒——C# 版已验证的「ink 居中」算法在 Rust 侧的可实现依据 |
| 串口 | `serialport` | Win COM / Linux tty / macOS IOKit；COM2xx 高编号口支持 |
| SSH | `russh`（MIT/Apache，SFTP 用 `russh-sftp`，M2） | 纯 Rust，密码 + 公钥认证，shell/PTY 通道成熟 |
| 异步 | `tokio` | 连接 IO 与 UI 事件桥 |
| 配置 | `serde` + `serde_json` | 与 C# 现有 schema 双向兼容（§3.4） |
| 凭据 | Windows：`dpapi` crate（CryptProtectData/UnprotectData） | 与 C# `ProtectedData` 同格式，`passwd_enc` 字段两版互认。Linux M1：明文 + 文件权限 0600 + 启动警告（与 C# 版 Linux 行为一致，待确认） |
| 构建 | cargo；Windows 目标 **以 VM 上 rustup 原生构建为主**，Linux 交叉编译（gnu target）为备 | 用户实机是 Sangfor VDI（虚拟 GPU，C# 版曾因 D3D11 卡顿加 `COMTOOL_SW_RENDER` 软渲染开关），渲染问题只有在该环境跑才可信；VM 有外网（NuGet 可用，rustup/crates.io 可达） |

**跨平台矩阵**：Win x64（主）、Linux x86_64/aarch64（开发 + 冒烟）、macOS 与 RK3588 上板 = 同一套源码加 target，M1 不做专门验证。

## 2. 代码组织

仓库内新目录 `comtool-rs/`（与 `avalonia/` 平级），cargo workspace：

```
comtool-rs/
  Cargo.toml                 # workspace
  crates/
    comtool-core/            # 配置模型（与 C# ComtoolConfig schema 兼容）、会话模型、公共类型
    comtool-term/            # 终端核心：alacritty_terminal 封装、网格→可见单元模型、
                             #   宽字形垂直居中算法 + 缓存、键盘→xterm 字节映射。无 UI 依赖，可 headless 测试
    comtool-conn/            # 连接层：serial（枚举/打开/DTR/RTS）、ssh（russh shell+pty）。M2 加 telnet/tcp/sftp
    comtool-app/             # eframe 二进制：主窗、tab 管理、终端 widget、会话侧栏、自检
```

依赖方向：`app → {conn, term, core}`；`conn → core`；`term → core`。`term` 不依赖 UI（headless 单测）。

## 3. 关键机制

### 3.1 终端数据流（单一路径，不做快照）

```
串口/SSH 读线程 → mpsc channel → tokio select → Term::handler(VTE) → Grid
                                                        ↓（每帧）
                                   egui 终端控件直接读 Grid 可见区绘制
```

**设计教训（来自 C# 线 r75v1/r76/r77）**：C# 库的「帧快照池 + 存活代际 + 行缓存共享」双数据源路径是「回放不复现、实机必现」类问题的温床（r75v1 行消失、r76b resize 未生效均源于此）。Rust 版 M1 单一数据源：渲染永远读当前 Grid，不引入快照。性能不足时（预期不会）再在 `comtool-term` 内部加快照，并强制带失效自检。

### 3.2 终端渲染与 CJK 垂直对齐

- 逐格绘制：可见区每格一个 glyph（空格跳过），`painter.text((cell_x, baseline_y − ascent + dy), Align2::LEFT_TOP, ch, font_id, color)`；`ascent/descent` 取自 `egui::FontMetrics`，`dy` 为宽字形垂直偏移。egui galley 有文本缓存，重复同字形命中缓存。
- 每格字体显式选择（不走 egui 自动 fallback）：启动时按字体族建 `char→FontId` 解析表（Consolas 优先，缺字形落 YaHei UI/Noto CJK，再落系统 fallback），确定、可单测。
- **CJK 垂直居中**（移植 C# 线已验证算法，公式同 `WideGlyphVerticalOffset`）：宽字形取 `ab_glyph` `hbbh()` ink 包围盒（1em 探针），`dy = (行中心 − 基线) − ink中心(相对基线)`，按 `(font_face, glyph_id)` 缓存。
  - **探针失败不缓存零值**（C# 线 r77 教训：零偏移被缓存后整会话钉死在原生位）；失败退化为 em 盒居中估算并记日志，下次行重建重试。
  - 对齐目标不靠「信公式」，以 §6 像素自检为验收。
- 光标：block（闪烁），跟随 `Term` 状态；选中：click-drag 选区 + 复制入剪贴板；粘贴入终端。

### 3.3 键盘映射

xterm 键序列映射表为纯函数（可单测）：可打印字符、Backspace/Enter/Tab、方向键（含 Ctrl/Alt 修饰 → `\x1b[1;5X` 族）、Home/End/PgUp/PgDn、F1-F12、Ctrl+letter、ESC。覆盖 vim/htop/top 日常操作。

### 3.4 配置兼容（与 C# 版双向兼容）

- 路径：`%APPDATA%\COMTool-Avalonia\config.json`（Linux：`~/.config/comtool-avalonia/config.json`），支持 `COMTOOL_AVALONIA_CONFIG_DIR` 覆盖——与 C# 版同一目录同一文件。
- 读：serde 宽松解析，未知顶层字段以原始 `serde_json::Value` 保留；写：原样合并回写 → C# 版读不丢字段（其 `JsonExtensionData` 兜底），Rust 版新字段 C# 版读入后亦保留。
- M1 读写字段：`serialSessions`、`sshSessions`、`skin`、`locale`、`encoding`、`connId`；其余字段只保留不改写。
- `passwd_enc`：Windows 用 DPAPI（`CryptUnprotectData`，与 C# `ProtectedData` 同格式）解密；保存新会话时同格式回写。
- 注意（写入文档）：两版不能同时打开同一串口/SSH 会话（独占资源），配置文件本身可共享。

### 3.5 自检与回归门（重建 gate，吸收 C# 线教训）

- `--selftest-replay-raw4`：内嵌 130513B 真实捕获流（`?2026` 剥离后 zlib+base64，同 C# r76 做法），4KB/33ms 回放，dump PNG + 像素测量。
- **判据修正（C# 线 r76/r77 教训）**：原生位判定 = 底差（CJK 底 − 同行拉丁基线）≥ +4.5 **且** ink 中心偏移 |CJK ink 中心 − 行中心| > 1.5px；**不再用顶差/topRel 单项**——raw4 行 0「你」字顶笔天然低 2px，C# 自检 topRel≥+4 单指标在 r76/r77 两轮均误报（实测其底差 +3、ink 中心偏差 +0.5px，为正常偏移态）。
- 其他测试：键盘映射单测、配置 roundtrip 单测（含未知字段保留）、alacritty_terminal 网格 golden 测试（headless）、CJK 偏移算法单测（给定字体文件断言 dy 值）。
- VM 上跑自检 → PNG 拉回 → PIL 独立复核（沿用 C# 线流程）。

## 4. M1 内部阶段

| 阶段 | 内容 | 出口 |
|---|---|---|
| M1.0（1-2 天） | eframe 窗口在 **VM（Sangfor VDI）** 上渲染成功（wgpu 后端选择 Vulkan/DX12 + 软件回退，必要时 `eframe::glow` GL 后端兜底）；VM 装 rustup；cargo 构建出 win-x64 exe | VDI 上不卡不黑屏，hello grid 可见 |
| M1.1（第 1 周） | `comtool-term`：Term 封装、键映射、网格绘制（ASCII+色）、回滚、选中复制；headless 单测 + raw4 回放网格断言 | ASCII 终端正确显示 raw4 回放 |
| M1.2（第 2 周） | 串口（枚举/打开/DTR/RTS）、tab 壳（开/关/切）、config 读写、会话侧栏 | 实机串口连 rk3588 可用 |
| M1.3（第 3 周） | CJK：字体解析表、宽字检测、ink 居中算法、raw4 回放像素自检 | 对齐基线达标（§6） |
| M1.4（第 4 周） | SSH（密码+密钥、PTY、resize 同步）、tab 状态保留、Linux 冒烟 | SSH 实机可用 |
| M1.5（第 5 周） | 自检门全量（回放+像素判定+回归清单）、Windows 打包（单 exe + zip）、用户验收 | §0 验收标准全过 |

合计约 5 周（与此前评估一致）。

## 5. 风险与对策

| 风险 | 对策 |
|---|---|
| VDI 虚拟 GPU 上 wgpu 异常（C# 线有 D3D11 卡顿史，曾加 `COMTOOL_SW_RENDER`） | M1.0 第一件事在 VDI 验证；wgpu 后端选择 + llvmpipe 软渲染回退；仍不行则 eframe glow（OpenGL）后端 |
| 新渲染管线下 CJK 对齐偏离基线（Skia→wgpu/ab_glyph，光栅化不同） | 算法自 C# 已验证版移植，但 M1.3 以 raw4 像素自检为硬门，不达标不进入 M1.4 |
| egui 逐格绘制性能（163×50 网格） | 空格跳过 + egui galley 缓存；预期无压力，若不足 M2 改 wgpu 自绘该控件 |
| russh / serialport 边角（高编号 COM、DPAPI、密钥格式 ed25519/rsa） | M1.2/M1.4 各有实机项；过渡期 C# 版并存作对照 |
| 双线并行（C# r78 + Rust M1） | C# 线以「r78 自检修正 + 用户 r77 构建复测」收尾即冻结；Rust 独立分支、独立 gate，互不阻塞 |
| M2 的 Zmodem 无现成 Rust crate | 不在 M1 范围；M2 依据现有 C# 3097 行实现自研 |

## 6. 验收基线（数字出处：plan-r75-draft / r75-r77 实测，VM 雅黑 14.5px，charH≈17.0）

- 偏移态（目标）：顶差 0..+2，底差 +2..+4，**ink 中心偏离行中心 ≤ ±1.5px**（主判据）。
- 原生位（bug 签名）：底差 +5，顶差 +2/+3，topRel +4.5..+6.5。
- 行 0 误报教训记录在案：顶差/topRel 单指标不判原生（字形顶笔高度因字而异，「你」顶笔低于「内」约 2px）。
- 功能面：raw4 回放 15 个 CJK 行全部偏移态；rk3588 实机 top/htop/vim 正常；用户截图复测表格行底差回到 +2..+4。

## 7. 默认决策（用户未反对即按此执行，可在批准时否决）

1. Rust 代码入现有仓库 `comtool-rs/` 目录，分支 `feature/rust-port`（C# 线在 `feature/avalonia-test-gate` 继续收尾）。
2. 配置与 C# 版共享同一 `config.json`（§3.4）。
3. Windows 构建以 VM 原生 rustup 为主、Linux 交叉编译为备。
4. C# 线收尾 = r78（自检判据修正 + raw4 改走 live 写入路径 + r74 窄窗假报修正）+ 用户对 r77 构建的实机复测；之后 CJK 问题在 C# 线冻结，对齐工作全部移交 Rust 线。

## 8. M2/M3 轮廓（本轮不细化）

- M2：SFTP 面板（russh-sftp）、Zmodem、Telnet/TCP/UDP、搜索、语法高亮、主题切换、录屏。
- M3：网络扫描、远程监控状态栏、宏/脚本、SFTP 图像/文本查看器、macOS 构建验证、（可选）RK3588 aarch64 目标。
- 每个里程碑沿用「自检门 + VM 部署 + 用户实机复测」流程。

## 9. 开放问题

1. C# 版 Linux 下 `passwd_enc` 的实际行为（明文？跳过？）——决定 Rust 线 Linux 凭据策略对齐口径（M1.2 前确认即可，不阻塞开工）。
2. M1.5 打包命名与安装方式：沿用 `COMTool-Avalonia-AOT` 目录惯例改 `COMTool-Rust`，还是独立 zip 名——M1.4 时定。
