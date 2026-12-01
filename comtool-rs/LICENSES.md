# 第三方依赖许可清单

仓库许可：LGPL-3.0-or-later（沿用上游 COMTool fork）。规则：仅引入
MIT / Apache-2.0 / BSD 系依赖；GPL/AGPL/双许可受限 crate 一律禁止。

| Crate | 版本 | 许可 | 用途 | 引入任务 |
|---|---|---|---|---|
| eframe | 0.37.0 | MIT OR Apache-2.0 | UI 宿主（wgpu/glow 后端） | T1 |
| egui | 0.37.0 | MIT OR Apache-2.0 | UI 框架 | T1 |
| alacritty_terminal | 0.26.0 | Apache-2.0 | 终端仿真核心 | T3 |
| fontdb | 0.24.0 | MIT OR Apache-2.0 | 系统字体枚举 | T4 |
| ab_glyph | 0.2.32 | MIT OR Apache-2.0 | 字形 ink 包围盒 | T4 |
| ttf-parser | 0.25.1 | MIT OR Zlib | TTC/字体解析 | T4 |
| image | 0.25.10 | MIT OR Zlib | 自检 PNG 导出 | T4 |
| flate2 | 1.x | Zlib | raw4 zlib 解码 | T3 |
| base64 | 0.22 | MIT/Apache-2.0/BSD-3 | raw4 base64 解码 | T3 |
| serialport | 4.10.1 | MPL-2.0 | 串口（T5 引入时复核） | T5 |
| russh | 0.65.4 | MPL-2.0 | SSH（T7 引入时复核） | T7 |
| tokio | 1.54.1 | MIT | 异步运行时 | T5/T7 |
| serde / serde_json | 1.x | MIT OR Apache-2.0 | 配置序列化 | T2 |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | 错误类型 | T2 |
| async-trait | 0.1.92 | MIT OR Apache-2.0 | SFTP 文件系统与冲突回调的异步 trait | M2-WP5 |
| russh-sftp | 4.0.0 | Apache-2.0 | SFTP 客户端子系统（M2-WP5 实测 4.0.0，默认特性下 SftpString=String，非 UTF-8 路径已在协议层 lossy） | M2-WP5 |
| rfd | 0.18.x | MIT | Windows 文件夹选择（运行在 M2-WP2） | M2-WP2 |
| regex | 1.x | MIT OR Apache-2.0 | Telnet 自动登录提示符匹配（传递：`regex-syntax` MIT OR Apache-2.0；`aho-corasick`/`memchr` Unlicense OR MIT，取 MIT） | M2-WP3 |
| portable-pty | 0.9.0 | MIT | Local 终端 PTY（传递：`nix` MIT、`filedescriptor` MIT、`serial2` BSD-2-Clause OR Apache-2.0、`shell-words`/`downcast-rs`/`anyhow`/`log`/`libc` MIT/Apache-2.0；Windows 目标另含 `winapi`/`winreg`/`bitflags`/`lazy_static`/`shared_library`，均 MIT/Apache-2.0） | M2-WP3 |

注：
- MPL-2.0（serialport/russh）为文件级 copyleft，与 LGPL-3.0 链接兼容（各文件
  保持原许可）；T5/T7 引入前在 VM 上 `cargo tree` 复核版本与许可。
- 随任务推进持续更新本表。
