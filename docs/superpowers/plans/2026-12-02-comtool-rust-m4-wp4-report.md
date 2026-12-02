# M4-WP4 宏核心实施回填

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m4-design.md`（§3.5 宏系统、§4 配置兼容、§5 架构、§7 偏离 9/11）。

**计划:** `docs/superpowers/plans/2026-12-02-comtool-rust-m4-wp4.md`。

**背景:** C# 4.1.7 源码已丢失；4.1.8 为依据反编译产物重建并打补丁的版本。本报告中的 C# 行为对照以该重建源码（`COMTool.Core/Macros/*`、`ComtoolConfig.cs`）与 VM 上实际运行结果为准。

## 提交

| 任务 | 提交 | 内容 |
|---|---|---|
| T1+T2 | `024ddc8` | 宏配置模型（`MacroConfig`/`MacroStepDto`、未知键保留、load 时旧格式迁移）；四类步骤 `MacroStep`、显示摘要、26 键按键表（xterm 序列 + Windows VK 码） |
| T3 | `2c6f904` | `.mxtmacros` 导入导出（C# `MacroFile` 编码，未知步骤跳过并警告） |
| T4+T5 | `ffad48b` | 录制合成（`MacroRecorder`，间隔 >1000 ms 插 Sleep、10 ms 取整、上限 1200 ms）；逐帧回放状态机（`MacroRun::tick`）与通配符匹配 `output_matches` |
| T6 | 本次提交 | 全量测试与 clippy、C# 双向读取验证、回填 |

T1 与 T2、T4 与 T5 合并提交的原因见「行为说明与偏离」。

## 本机验证

- `cargo test --workspace`：44 个测试目标，503 项通过，0 失败。宏相关：`macros_config` 7、`macro_file` 8、`macro_run` 6，模块内 12（摘要/DTO 往返/按键表/迁移幂等/录制 5 项）。
- `cargo clippy --workspace --all-targets -- -D warnings`：无告警。
- 新增依赖：无。计划原列 `regex`，最终实现用字符级通配符匹配替代正则，`comtool-core` 不引入该依赖。

## 配置互通验证（VM 172.16.66.163）

C# 实例：`C:\Users\zhangrui\COMTool-Avalonia-AOT\COMTool.App.exe`（原运行实例 PID 33400，未触碰）。用临时配置目录各跑 10 秒后按 PID 终止所启动的实例，不碰原实例。

1. **Rust 读旧格式**：输入含旧式宏 `{"name":"legacy","text":"ls -l","appendEnter":true,"future":7}` 与一个带 `steps` 的宏。Rust `AppConfig::load` 迁移后：旧宏得到 `text` + `RETURN` 两步，带 steps 的宏不动；保存后 `steps` 与 `text`/`appendEnter`/`future`/`unknownKey` 同存于文件（`load_migrates_and_save_keeps_both_shapes` 覆盖）。
2. **C# 读 Rust 写出的文件**：上述 Rust 保存结果放入 `rs-csharp-interop/rust-saved/`，C# 启动日志 `Config loaded` 无异常，重读文件两个宏的步骤、名称、字段均保留，未知键 `unknownKey`/`future` 未丢。
3. **C# 读旧格式并回写**：原始旧格式放入 `rs-csharp-interop/legacy/`，C# 启动即迁移并保存：`legacy` 宏得到 `steps=[text "ls -l", key RETURN]`，未知键保留。此步同时验证了 C# 端的迁移判据（`steps` 非空不迁移、`text` 为空不迁移）与 Rust 一致。

`.mxtmacros` 对照：VM 常见位置（`COMTool-Avalonia*` 目录、用户目录、Documents）未发现现成真实样例，全盘 `dir /s` 超时未完成；按计划用按 C# `MacroFile` 手写的样例覆盖：编码往返（文本含 `:`、换行名）、未知类型 999 跳过警告、无冒号畸形步骤警告、空宏跳过警告、重名保留第一个、`SLEEP`/`SLEEPEQUAL` 两形态、热键段非 0 值警告并丢弃、未知 `[Section]` 忽略。

## 行为说明与偏离

- **合并提交**：T1 与 T2、T4 与 T5 分别合并在同一提交（`024ddc8`、`ffad48b`）——两次会话中断导致中间提交丢失，代码与测试已完整，提交信息覆盖两个任务的范围。
- **迁移边界**：C# 迁移后把 `text` 清空（`macro.Text = ""` 后保存）；Rust 保留旧字段（`text` 原值 + `steps` 并存），写回时旧字段继续输出。两边都以 `steps` 非空为「已迁移」判据，交叉读写不会二次迁移。
- **等待通配符**：spec §7 偏离 11。C# 把通配符拼成正则 `^.*(段1.*段2…).*$` 但未开多行模式，^ 只锚定全文首行，实际只命中首行；Rust 按行逐一匹配，等价于把行首/行尾锚点应用到每一行。无通配符时两边都是整段子串包含（大小写不敏感，可跨行）。
- **Wait 编码**：spec §7 偏离 9。`4:0:<timeout>:WAIT:<pattern>` 是 COMTool 自有扩展，MobaXterm 原生 wait 编码未观测到；导入遇未知类型跳过并警告，不中断整个文件。
- **回放调度**：C# 为 async/await 循环，Rust 为 `tick(now_ms, sink)` 逐帧状态机（UI 每帧推进，不真实 sleep）。语义对齐点：文本 `KeyDelayMs=0` 整段发送、>0 逐字符且最后一个字符后仍等一拍；Sleep 0 不等待；Wait 进入时立即查一次、之后每 50 ms 轮询、超时跳过继续；取消在任意步骤边界生效。
- **录制合成**：事件间隔 >1000 ms 插 Sleep，`(ms/10).round()`（远离零）×10 后按 1200 ms 封顶；停止前的尾随间隔同样记录；不在 26 键表内的按键名忽略；控制字符除 `\t`/`\r` 丢弃。
- **按键表**：26 个键名大小写不敏感；xterm 序列与 Windows VK 码逐项照抄 C# `MacroKeys.Map`；未知键不发送（回放）/不记录（录制）。

## 遗留

- 宏界面（列表、编辑器、录制入口、热键绑定与冲突检查、`.mxtmacros` 导入导出对话框）在 WP5。
- 真实板端 `.mxtmacros` 文件导入实测待有样例后补。
