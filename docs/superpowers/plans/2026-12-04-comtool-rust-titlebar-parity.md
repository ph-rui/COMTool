# T15：自绘标题栏、PE 图标与整窗布局对齐

依据 2026-12-04 的 1038×730 像素级对照结果，逐项消除 Rust 版与 C# 版的
窗口级差异。C# 基准文件：`avalonia/src/COMTool.App/Views/MainWindow.axaml`
（RootGrid、TitleBar、BodyGrid、EmptyState）、`Styles/AppStyles.axaml`
（TitleBarButton、PinButton、RailButton）及主题资源字典。

## 范围

1. PE 图标：用 C# `logo.ico` 生成 `icon.res`，构建时链接到 Windows 可执行文件。
2. 窗口图标：标题栏 19px 位图直接绘制，窗口/任务栏图标仍由 eframe 设置。
3. 自绘 35px 标题栏：19px logo、12px 标题、pin、最小化/最大化/关闭，
   底边 1px `#b4b4b4`；拖拽移动、双击最大化、右键主题菜单、边缘缩放。
4. 无标签时隐藏标签条与汉堡按钮；空态按 C# `*,20,6,20,6,32,2*` 布局。
5. BodyGrid 右侧/底部 10px 外边距、侧栏与内容之间 3px 分隔条（可拖拽，
   宽度 260–360 并写入 `sessionSidebar.width`）。
6. rail 按钮 44px 高、下沿 1px 分隔线（选中态不画线）。

## 验收

- `cargo test --workspace` 全绿，`cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- VM 重建后 `ExtractAssociatedIcon` 返回 COMTool logo，而不是通用程序图标。
- 1038×730 截图：标题栏高 35、logo 起点 (6,8)、标题文字起点 x=30、
  pin 起点 x=144、窗口按钮各 35px；空态两行文字与按钮位置与 C# 差 ≤1px；
  无标签时内容区从 y=35 开始且无汉堡按钮。
- 新旧 C#/Rust 截图与 2× 对照图记录尺寸、字节数与 SHA-256。

## 结果（2026-12-04）

- 代码提交 `190253d`；路线图与本计划随其后的 docs 提交。
- 本机 `cargo test --workspace` 53 个目标、562 项通过；
  `cargo clippy --workspace --all-targets -- -D warnings` 无告警。
- VM 重建并部署（84,765,184 B，2026-12-04 19:42:14）；原 C# 实例 PID 33400 未触碰。
- 验收实测（`shot-ui-rust-t15.png`，1038×730，
  SHA-256 `f1f0b47a953aa77e41f5a1f088f22e707a6ff36b63e33535cf47367fcfc42070`）：
  标题、logo、pin、三个窗口按钮、会话卡片边界与 rail 分隔线均与 C#
  逐像素一致；空态第一行文案与「+」按钮重合，第二行差 1px；
  `ExtractAssociatedIcon` 取出的图标与 C# 版逐像素一致。
- 对照图：`ui-t15-sessions-compare.png`、`ui-t15-title-compare.png`、
  `ui-t15-empty-compare.png`，尺寸与 SHA-256 见报告 §5.3。
- 无边框窗口的 1px 阴影偏移由截图脚本按客户区取样补偿；其余残余差异见报告 §7。
