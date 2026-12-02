# M3-WP9 端到端验收与收尾实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 完成 M3 全部七条验收线的证据汇总，补跑 VM 单元测试，清理验收遗留的计划任务与进程，更新路线图状态，推送 `feature/rust-port`。

**Architecture:** 不新增产品代码。以既有 WP6–WP8 的截图、脚本输出与单元测试为证据，在 VM 上补跑一次 `cargo test --workspace` 验证 Windows 侧单元测试，随后把证据、哈希与未完成项写入本文件，并更新路线图。

**Tech Stack:** 既有 `tools/vm-rust-deploy.py`（paramiko）、`schtasks`、`netsh advfirewall`、`cargo test --workspace`。

**Spec:** `docs/superpowers/specs/2026-12-02-comtool-rust-m3-design.md`（§6 WP9、§8 测试口径、§9 里程碑）。

## Global Constraints

- 不操作 10.0.9.2；不启动或终止 VM 上的 C# `COMTool.App.exe`。
- 只清理 Rust 移植验收产生的计划任务（`comtool-wp5-probe*`、`COMToolWp6/7/8`）与 `comtool-app.exe`/`iperf3.exe` 残留；C# 相关任务与前缀 `COMTool` 的既有任务不动。
- VM 命令经 SSH 执行；测试构建须加载 `vcvars64.bat` 并设 `AWS_LC_SYS_PREBUILT_NASM=1`。
- 七条验收线以「实测记录或书面偏离」收口，缺证据的项目如实写入未完成项，不补造数据。
- 提交信息用 `docs(rust):`。

## Review Focus

1. **VM 单元测试环境**：SSH 会话没有 MSVC 环境变量，未加载 `vcvars64.bat` 会链接失败；失败不得记作产品缺陷。
2. **任务清理边界**：`comtool-wp5-probe*` 是 M2 验收遗留；`COMToolHotplug` 等既有任务属于早前环境，不得删除。
3. **C# 进程**：`COMTool.App.exe` 在会话 1 运行，任何 `taskkill /im` 都不能命中它。
4. **证据一致性**：截图重算 SHA-256 必须与 WP6–WP8 回填表一致；不一致以现存文件为准并说明。
5. **未完成项**：板端 Iperf、真实板端 `sz`、`172.16.66.48:23` telnetd、连接成功状态点仍被硬件或环境阻塞，需在收尾中明确列出。

---

### Task 1: VM 单元测试

**Files:**
- 无（仅执行与记录）

- [x] **Step 1: 在 VM 上跑全量单元测试**

```bash
cd /tmp/opencode/COMTool
cat > /tmp/opencode/vm-cargo-test.py <<'EOF'
import subprocess, paramiko
passw = subprocess.check_output(["/tmp/opencode/askpass-win.sh"]).decode().strip()
c = paramiko.SSHClient(); c.set_missing_host_key_policy(paramiko.AutoAddPolicy())
c.connect("172.16.66.163", username="zhangrui", password=passw, timeout=30)
cmd = ('cmd /c "call D:\\vsbt\\VC\\Auxiliary\\Build\\vcvars64.bat >nul && '
       'set AWS_LC_SYS_PREBUILT_NASM=1 && cd /d D:\\Users\\zhangrui\\comtool-rs && '
       'cargo test --workspace 2>&1"')
_, out, err = c.exec_command(cmd, timeout=3600)
print(out.read().decode("utf-8", "replace"))
print(err.read().decode("gbk", "replace"))
c.close()
EOF
python3 /tmp/opencode/vm-cargo-test.py | tail -60
```

Expected: 各测试目标 `test result: ok`，汇总 42 个目标、408 项通过、0 失败；`cargo test` 退出码 0。

- [x] **Step 2: 记录结果**

把实际目标数、通过数、失败数与耗时写入本文件「实施回填」。

---

### Task 2: VM 环境清理与残留检查

**Files:**
- 无（仅执行与记录）

- [x] **Step 1: 删除 Rust 验收遗留任务**

```bash
python3 - <<'EOF'
import subprocess, paramiko
passw = subprocess.check_output(["/tmp/opencode/askpass-win.sh"]).decode().strip()
c = paramiko.SSHClient(); c.set_missing_host_key_policy(paramiko.AutoAddPolicy())
c.connect("172.16.66.163", username="zhangrui", password=passw, timeout=30)
def run(cmd):
    _, out, err = c.exec_command(cmd, timeout=120)
    return out.read().decode("utf-8", "replace"), err.read().decode("gbk", "replace")
for name in ("comtool-wp5-probe", "comtool-wp5-probe2", "comtool-wp5-probe3"):
    o, e = run("schtasks /delete /tn %s /f" % name)
    print(name, (o + e).strip()[:200])
c.close()
EOF
```

Expected: 每个任务输出「成功」或「找不到」。

- [x] **Step 2: 核验无遗留**

```bash
python3 /tmp/opencode/vm-inspect.py 2>&1 | grep -vE "Cryptography|TripleDES|from cryptography"
```

Expected:
- 防火墙规则：无 `COMTool` 名称的规则（WP8 的 5201 规则已删）。
- 计划任务：无 `COMToolWp6/7/8`，无 `comtool-wp5-probe*`。
- 进程：仅 C# `COMTool.App.exe`；无 `comtool-app.exe`/`iperf3.exe`。

---

### Task 3: M3 证据汇总

**Files:**
- Modify: `docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp9.md`

- [x] **Step 1: 重算八张截图哈希**

```bash
cd /tmp/opencode/vm-rust-artifacts
sha256sum wp6-*.png wp7-*.png wp8-*.png
stat -c '%n %s' wp6-*.png wp7-*.png wp8-*.png
```

Expected: 与 WP6/WP7/WP8 回填表一致；若不一致，以现存文件为准并在回填中注明原因。

- [x] **Step 2: 填「实施回填」**

按七条验收线逐条给出结论、命令、证据文件；列出未完成项与偏离。

---

### Task 4: 状态更新、提交与推送

**Files:**
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`
- Modify: `docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp9.md`

- [x] **Step 1: 更新路线图**

- 顶部状态改为 M1、M2、M3 已交付、M4 待排期（保留原始日期并注明更新日期）。
- `### M3：网络诊断与服务器扩展` 标题加「已完成 2026-12-02」。

- [x] **Step 2: 提交并推送**

```bash
git add docs/superpowers/plans/2026-12-02-comtool-rust-m3-wp9.md \
        docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "docs(rust): M3-WP9 端到端验收汇总与收尾"
git push origin feature/rust-port
```

Expected: 推送成功，工作区干净。

---

## 实施回填（2026-12-02）

### 七条验收线

| # | 验收线 | 结论 | 证据 |
|---|---|---|---|
| 1 | 网络扫描 172.16.66.1–254 列出存活主机与开放端口 | 完成 | VM 实测 77 台在线、7 列服务状态；`wp6-netscan.png` |
| 2 | 端口扫描 172.16.66.48 1–1000 与 `ss -ltn` 一致 | 完成 | 22/111/139/445；`wp6-portscan.png` |
| 3 | Iperf 出吞吐 | 完成（服务端） | VM 随包 `iperf3` 监听 5201；Linux 主机 172.16.66.48 实测 sender 71.7 Mbits/sec、receiver 64.9 Mbits/sec；`wp8-iperf.png` |
| 4 | SSH/SFTP 客户端可列目录并读写 | 完成 | paramiko 对 VM 2222 端口列主目录 451 项、上传/读回/删除字节一致；`wp7-ssh.png` |
| 5 | Telnet 客户端连入可交互 | 完成 | TCP 客户端回显 `hello wp7`，日志含连接与行内容；`wp7-telnet.png` |
| 6 | Cron 配置任务按时执行、日志可见 | 完成 | `startWithApp=true` 自启，`* * * * *` 触发命令写出 `wp8-cron-ok.txt`，日志含执行与 `结束 (exit 0)`；`wp8-cron.png` |
| 7 | NFS/VNC 启动后输出占位状态 | 完成 | 各写一行「暂未实现」，行保持未运行；`wp8-nfs.png`、`wp8-vnc.png` |

C# 同参对比按预登记偏离 2 执行：不操作 10.0.9.2，改以独立客户端与独立工具比对，参数与差异逐条记录在 WP6–WP8 回填。

### VM 单元测试（Windows Server 2019）

- 命令：SSH 会话中 `call D:\vsbt\VC\Auxiliary\Build\vcvars64.bat`，`AWS_LC_SYS_PREBUILT_NASM=1`，`cargo test --workspace`。
- 结果：42 个测试目标，391 项通过，0 失败。
- 与 Linux 侧 408 项的差额为平台条件编译用例（Unix 专属路径在 Windows 不编译，反之亦然）；两平台均无失败。

### 环境清理

- 删除 M2 验收遗留的计划任务 `comtool-wp5-probe`、`comtool-wp5-probe2`、`comtool-wp5-probe3`。
- 核验：无 `COMToolWp6/7/8` 任务，无 `COMTool` 名称的防火墙规则，无 `comtool-app.exe`/`iperf3.exe` 残留。
- 保留：早前环境已有的 `COMToolHotplug`、`COMToolListProbe`、`COMToolPackInteractive`、`COMToolProjectProbe`、`COMToolTerminalProbe` 与运行中的 C# `COMTool.App.exe`（未触碰）。

### 截图清单

| 文件 | 大小 | SHA-256 |
|---|---|---|
| `wp6-netscan.png` | 83,056 B | `c464243aab2f628b6f0377256ac1c78c3ba833a4eaf48b0dcc84104e1775e290` |
| `wp6-portscan.png` | 72,841 B | `df44f88f3a0055d569169a89ab5a0375bee92b6f0fad9b8ef22d84fcfe1731b4` |
| `wp7-ssh.png` | 104,981 B | `f731a3cca7b2e43704f061424d6f81fcf0a51246c3f67fd4fbf52c6dbc7129ed` |
| `wp7-telnet.png` | 95,614 B | `39486e16de975a0ee94c0916ba6c9a82ad79f8d4670b80f8db99767d216646bb` |
| `wp8-cron.png` | 99,483 B | `867049110a235aa156665869a395366e660025faa56d5aafa902681ffb8b327c` |
| `wp8-nfs.png` | 93,272 B | `3f7047602df2b6316e0d09d35099861cc362927410d419d5071b8a7f48dd4239` |
| `wp8-vnc.png` | 91,592 B | `e26238674e8534ab18a51ae7fd551cc276dba82ed105b5275aef3a65e1475997` |
| `wp8-iperf.png` | 113,463 B | `92e9cd8208d2980af8f0dc34d01795cc8d5b988d27835caddb94778529b5df71` |

八张图与 WP6–WP8 回填表逐一一致（重算校验）。

### M3 之外的遗留

- 板端 Iperf 客户端：服务端已在 VM 实测，板端客户端待硬件。
- 真实板端 `sz` 落盘：需串口设备（M2 Zmodem 项）。
- `172.16.66.48:23` telnet 服务：该主机尚无 telnetd 监听（M1 验收项）。
- 串口连接成功后的状态点变绿：需实机插设备，COM2/210 当前被 C# 实例占用。

以上不计入 M3 七条验收线，M3 本身已全部收口。
