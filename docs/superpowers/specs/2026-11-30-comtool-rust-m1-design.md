# COMTool Rust 移植 M1 —— 串口 + SSH 终端核心

日期：2026-11-30。状态：已获方向批准（全量对等为终局，先做 M1）。
分支：`feature/rust-port`（自 `feature/avalonia-test-gate` b6f07db 分出）。
上位文档：本文件是 M1 实施 spec；M2/M3 范围见 §8，本轮不细化。

## 0. 背景（为什么重写）

- 4.1.7 库源码已丢失，4.1.8 为反编译重建 + 补丁；每次修 bug 需
  反编译树改码 → `dotnet pack` → 替换本机/VM 两处 NuGet 缓存 → 全量 gate → 部署，
  链条长且易错（r67.12 系列共 11 轮部署才定位到 CJK 垂直对齐根因）。
- 根因已查明（r77 库修复已实现并部署）：宽字形垂直偏移在冷启动期探针失败时
  把零偏移缓存进 `_wideVOffsets` 且行缓存不失效，导致整会话钉死原生位。
  该机制在 Rust 重写里以「探针失败不缓存零值」直接规避。
- 用户决定：Rust 全量重写，终局功能对等（MobaXterm 22.1 级），分阶段交付，
  本轮实现 M1。

## 1. M1 范围

**做**：
- 串口连接（枚举/打开/波特率/数据位/校验/停止位/流控/DTR/RTS，高编号 COM 口）
- SSH 连接（密码 + 私钥认证，PTY shell，resize 同步）
- 终端仿真：ANSI/VT100/VT220 全序列、256 色 + truecolor、回滚、清屏
- CJK 垂直对齐达标（验收基线见 §5.2）
- 多 tab：打开/关闭/切换，状态保留
- 配置：读写与 C# 版同一 `config.json`（`%APPDATA%\COMTool-Avalonia\config.json`，
  `COMTOOL_AVALONIA_CONFIG_DIR` 可覆盖），未知字段原样保留 → 两版可混用
- 凭据：Windows 下 DPAPI 解密既有 `passwd_enc`；Linux 开发环境明文 + 0600
- 自检：`--selftest-replay-raw4`（真实 130513B 字节流回放 + 像素测量）、
  `--selftest-cjk`（对齐判据）、`--selftest-config`（配置 roundtrip）
- 平台：Windows x64 实机验收（用户 VDI），Linux x64 开发/冒烟

**不做（M2+）**：SFTP 面板、Zmodem、Telnet/TCP/UDP、网络扫描、远程监控、
录屏、宏、语法高亮、主题切换、搜索、图像协议（sixel/kitty）、SSH 隧道。

## 2. 技术选型（2026-11 核实）

| 层 | 选型 | 版本 | 理由 / 否决项 |
|---|---|---|---|
| 仿真核心 | `alacritty_terminal` | 0.26.0 | Alacritty/Zed 同源，VTE 级解析 + 网格 + 回滚；Apache-2.0；`pub use vte` 免引第二份解析器 |
| UI | `eframe`（egui）+ `system_fonts` 特性 | eframe 0.37 | 即时模式，适合工具型高密度界面；MIT；`system_fonts` 直接取系统字体（雅黑/Noto），免打包字体 |
| 渲染 | eframe 默认 wgpu | — | VDI 风险 → M1.0 第一件事验证；回退路径：`glow` 后端（eframe 支持） |
| 串口 | `serialport` | 4.x | Win COM / Linux tty / macOS IOKit |
| SSH | `russh` | 0.65 | 纯 Rust，PTY + shell channel；SFTP 的 `russh-sftp` 留 M2 |
| 异步 | `tokio` | 1.x | 连接 IO 与 UI 事件桥 |
| 字体度量 | `ab_glyph` + `ttf-parser` + `fontdb` | 最新 | 取 CJK 字形 ink bbox（`Glyph::hbbh()`），移植 C# 已验证的居中算法 |
| 图像 | `image` | 0.25 | 自检 PNG 导出 |
| 序列化 | `serde`/`serde_json` | 1.x | config.json 兼容 |
| 凭据 | `dpapi`（win） | — | 与 C# `ProtectedData`（CryptProtectData, CurrentUser）同格式互读 |

否决项：iced（开发节奏慢、复杂控件需摸内部管线，COMTool 属工具型界面 egui 更合适）；
slint（GPL/商业双许可，与仓库 LGPL-3.0 冲突）；Tauri（引入 Web 栈，非纯 Rust）。

## 3. 架构

```
comtool-rs/                      （仓库顶层新目录，与 avalonia/ 平级）
├── Cargo.toml                   workspace
├── rust-toolchain.toml          pin 1.100.1（与开发机一致）
└── crates/
    ├── comtool-core/            纯逻辑，无 UI/IO 依赖
    │   └── config.rs            AppConfig/SerialSession/SshSession（serde），
    │                            未知字段保留（顶层 Value 捕获），DPAPI 加解密
    ├── comtool-term/            终端核心，无 UI 依赖（headless 可测）
    │   ├── term.rs              alacritty Term 封装：write/resize/viewport/
    │   │                        可见区快照（Cell {ch, fg, bg, flags} 拷贝）
    │   ├── draw.rs              可见区 → FrameDraw{bg rects, glyphs[(x,y,ch,font,fg,bg)], cursor}
    │   ├── cjk.rs               宽字形 ink 居中：(face,glyph)→dy 缓存，
    │   │                        探针失败返回 None（不缓存）
    │   ├── keys.rs              egui key event → xterm 字节序列（纯函数）
    │   └── selftest.rs          raw4 回放（内嵌 zlib+base64）+ 像素测量 + 判据
    ├── comtool-conn/            连接层
    │   ├── serial.rs            serialport：枚举/打开/DTR-RTS/读线程→channel
    │   ├── ssh.rs               russh：auth(password|key)→shell→pty-req，
    │   │                        resize 同步，断线检测
    │   └── conn.rs              trait Conn { rx/tx/resize/status }，统一接口
    └── comtool-app/             eframe 二进制
        ├── main.rs              参数：--selftest-*、--config
        ├── app.rs               ComtoolApp：tab 管理、布局
        ├── term_view.rs         egui 终端控件：FrameDraw → painter，
        │                        键盘/滚轮/选区输入
        └── sidebar.rs           会话列表（config 读入，M1 只读 + 新建串口/SSH 会话）
```

依赖方向：`app → {conn, term, core}`；`conn → core`；`term → core`。

### 3.1 数据流（单一数据源，无快照）

```
串口读线程 / russh 事件 → mpsc → UI 线程:
    term.write(bytes)            // VTE 解析进 Grid
    （渲染每帧直接读 term.grid() 可见区，构建 FrameDraw）
键盘/剪贴板 → keys::to_bytes → conn.tx → 对端
窗口 resize → term.resize(cols,rows) → conn.resize → pty/远端（SSH: window-change）
```

**明确不引入** C# 库的「帧快照池 + 代际 + 行缓存共享」双路径（r75v1 行丢失、
r76b resize 失灵的根源）。若 M1 性能不足，快照只允许加在 `comtool-term` 内部，
且必须随每次 write 失效——自检会钉死这个不变量。

### 3.2 CJK 垂直对齐（移植已验证算法）

- 行基线 y = rowTop + baseline_px，`baseline_px = FontMetrics(主字体).ascent + leading`
  的等效量（M1.3 用雅黑实测标定，与 C# 版 `FormattedText("W").Baseline` 对齐）。
- 宽字形 dy = (rowCenter − inkCenter)，ink 取自 `ab_glyph hbbh()`（1em 探针），
  与 C# `WideGlyphVerticalOffset` 同式；缓存键 (font, glyph)。
- **探针失败（ink 宽 ≤0 / hbbh 退化）→ 返回 None：本次按 dy=0 渲染，不写缓存**
  （C# r77 教训：零值必须可重试）。
- 主字体无该字形 → 走回退字体族（fontdb 枚举：YaHei UI → Noto CJK → 首个含字形者），
  回退字体同样过居中算法。
- 窄字形（拉丁/数字/ASCII）dy=0，钉在基线上。

### 3.3 键位映射（keys.rs，纯函数 + 表驱动单测）

可打印字符、Enter/Backspace/Tab/ESC、方向键（含 Ctrl/Alt → CSI 1;5x 族）、
Home/End/PgUp/PgDn、F1–F4、Ctrl+C/D/L 等，覆盖 vim/htop/top 日常操作。
表驱动测试：每个映射一个用例。

### 3.4 配置兼容

- `AppConfig` 只建模 M1 用到的键：`skin/locale/encoding/serialSessions/sshSessions`
  + 顶层 `#[serde(flatten)] extra: Map<String, Value>` 兜底。
- 写回时把 `extra` 原样合并 → C# 版（`JsonExtensionData`）读回无损，反之亦然。
- `passwd_enc`：base64 的 DPAPI blob（CurrentUser scope）。Rust 侧 `dpapi` crate
  CryptUnprotectData 可解；新存会话同格式加密写回。Linux 下无 DPAPI：
  解密失败 → 提示手动输入（不阻塞连接）；新存会话明文 + 警告。

## 4. 验收判据（自检用，全部量化）

1. **回放判据（修正版，替代 C# 的 topRel 单指标）**——逐行测量（ink 法，
   阈值 lum>102，排除边框列）：
   - 偏移态（PASS）：`|CJK_ink中心 − 行中心| ≤ 1.5px` 且 底差 ∈ [2, 4.5]
   - 原生位（FAIL）：底差 ≥ +4.5 且 顶差 ≥ +2
   - 「你」字顶笔天然低 2px 不再误判（底差 +3、中心 +0.5 → PASS）。
2. raw4 全量回放（127489B，?2026 已剥离）：15 个 CJK 行全 PASS；
   网格文本与 XTerm.NET 回放基线一致（golden text，M1.1 冻结）。
3. 功能面：top/htop/vim 全屏、256 色、回滚 100 行、Ctrl+C 中断、窗口缩放
   （100→124→100 列，内容 reflow 正确）。
4. 配置：用用户真实 config.json 打开（脱敏副本入 fixtures），串口/SSH 会话
   条目可列出、可连接、密码可解密。
5. 两版混用：Rust 版改 config 后 C# 版读回不崩、字段不丢（抽 3 字段验证）。

## 5. 里程碑

| 阶段 | 内容 | 验收 |
|---|---|---|
| M1.0（1–2 天） | workspace 脚手架 + eframe 窗口在 **VDI 实机** 渲染 hello + 系统字体加载 | VDI 上窗口可见、中文显示正常；Linux Xvfb 同 |
| M1.1（第 1 周） | comtool-term：Term 封装 + FrameDraw + ASCII/256 色 + 回滚 + 键盘映射 + raw4 回放 grid 级 golden 测试 | headless 回放 189 帧，末屏文本逐格比对通过 |
| M1.2（第 2 周） | comtool-conn 串口 + tab 壳（开/关/切、标题、状态）+ config 读写 | 实机串口连 rk3588 收发正常；config roundtrip 测试 |
| M1.3（第 3 周） | CJK：字体解析表 + ink 居中 + 像素自检 `--selftest-replay-raw4` | VM 上 15 个 CJK 行全 PASS（§4.1 判据） |
| M1.4（第 4 周） | russh SSH（密码/密钥、PTY、resize、断线提示）+ 会话侧栏 | SSH 实机可用 |
| M1.5（第 5 周） | 自检全量入 gate、单文件 exe 打包（win-x64 + linux-x64）、用户验收 | §4 全过；两版并存一周无回归 |

## 6. 风险与对策

| 风险 | 对策 |
|---|---|
| VDI 虚拟 GPU 上 wgpu 渲染异常（C# 线有 D3D11 卡顿史） | M1.0 首个验收点就是 VDI 窗口；失败则 eframe 切 `glow`（GL）后端 |
| egui 逐格 glyph 绘制性能（163×50 格） | 空格跳过 + galley 缓存；不达标则仅终端控件切 wgpu 自绘（M2 预留） |
| CJK 对齐在新渲染管线偏离基线 | 判据 §4.1 硬门；偏差只调 dy 标定常数，不动架构 |
| 双语言栈过渡期（C# 收尾 + Rust 起步） | C# 线仅剩 r78 自检修正 + 用户 r77 复测，1–2 轮内冻结 |
| russh 握手边角（kex/algo 协商） | M1.4 用用户真实主机验证；失败再评估 ssh2（libssh2） |
| dpapi crate 成熟度 | 仅 2 个调用（加/解密）；失败回退手动输密码，不阻塞 |

## 7. 遗留问题（不阻塞开工）

1. C# 版 Linux 下 `passwd_enc` 行为（明文？跳过？）——M1.2 前在 C# 代码里确认。
2. Rust 版独立目录 `comtool-rs/` 还是独立仓库——默认同仓库新目录 + 新分支，
   便于 PLAN 文档与 fixtures 共享。
3. M1.5 打包命名：默认 `comtool-rs-win-x64.zip`，与 C# zip 并存不覆盖。

## 8. M2 / M3 轮廓（本轮不细化）

- M2：SFTP 面板（russh-sftp）、Zmodem 自研、搜索、主题、Telnet/TCP。
- M3：网络扫描、远程监控状态栏、录屏、宏、SSH 隧道、macOS/aarch64 构建。
