# COMTool Rust 版（comtool-rs）

COMTool 的 Rust 全量重写，目标终局与 C# 版功能对等（MobaXterm 22.1 级），分阶段交付。当前实现 M1：串口 + SSH 终端核心。

## 与 C# 版的关系

- 读写与 C# 版同一 `config.json`（`%APPDATA%\COMTool-Avalonia\config.json`，`COMTOOL_AVALONIA_CONFIG_DIR` 可覆盖）。未知字段原样保留，两版可混用同一配置文件。
- 凭据：Windows 下用 DPAPI（CryptProtectData / CryptUnprotectData，CurrentUser）与 C# 的 `ProtectedData` 互读；Linux 开发环境为明文 + 0600。
- 两版部署目录并存，互不覆盖。

## 版本史披露

- 4.1.7：COMTool.Core 库的源码已丢失，现存代码为 4.1.8 反编译重建 + 补丁。
- 4.1.8 的 CJK 垂直对齐问题在 r77 库修复中定位：宽字形垂直偏移在冷启动期探针失败时把零偏移缓存进 `_wideVOffsets` 且行缓存不失效，导致整会话钉死原生位。
- 本重写以「探针失败不缓存零值」在实现层面规避该机制，并对齐判据内置像素自检（`--selftest-replay-raw4`）。

## 构建

```sh
cargo build --release
```

- 工具链：stable（`rust-toolchain.toml` 声明 `channel = "stable"`），Windows x64 MSVC / Linux x64。
- Windows 构建需 VS Build Tools（`build-vm.ps1` 经 vswhere 定位 vcvars64.bat 提供 link.exe）；无 NASM 时脚本设 `AWS_LC_SYS_PREBUILT_NASM=1`，用 aws-lc-sys 自带 MSVC 预编译 .obj 规避 NASM 依赖。
- UI 为 eframe（egui）0.37，默认 wgpu 后端；wgpu 不可用时设 `COMTOOL_RS_RENDERER=glow`。
- 依赖许可见 `LICENSES.md`；本项目 `LGPL-3.0-or-later`。

## 自检

| 命令 | 内容 |
|---|---|
| `--selftest-smoke` | headless 冒烟：伪串口 → conn → Term → CPU 光栅，验渲染循环 |
| `--selftest-replay-raw4` | 全量回放 raw4 末屏（119×37）→ 像素逐行判定 CJK 垂直对齐，写 `raw4-cjk.png`；有 Native 行 exit 2 |

`--selftest-replay-raw4` 的判据（spec §4.1）：Aligned ⟺ 中心偏差 ≤1.5px 且底差 ∈ [2.0, 4.5]；Native ⟺ 底差 ≥+4.5 且顶差 ≥+2。底差窗口按雅黑（基线 ≈ 行高 70%）标定；Linux Noto（基线 ≈ 行高 80%）下对齐行底差 ≈0，判 Uncertain 容忍，硬门为「无 Native」。

## 平台

- Windows x64：实机/VM 验收（wgpu 下截图用窗口区域 CopyFromScreen，eframe 的 `EFRAME_SCREENSHOT_TO` 在 wgpu 后端不可用）。
- Linux x64：开发/冒烟（Xvfb + mutter）。

## M2 路线（未实现）

SFTP 面板、Zmodem、Telnet/TCP/UDP、网络扫描、远程监控、录屏、宏、语法高亮、主题切换、搜索、图像协议（sixel/kitty）、SSH 隧道。
