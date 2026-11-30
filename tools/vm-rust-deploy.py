#!/usr/bin/env python3
"""T10: VM（172.16.66.163）原生构建 + 渲染验证编排（paramiko）。

用法:
  python3 tools/vm-rust-deploy.py [step|all]
  step: setup    核验 rust 工具链 + 配置 cargo rsproxy 镜像（static.crates.io 在 VM 不可达）
        source   上传 comtool-rs 源码（tar.gz，排除 target/）并解压到 D:\\Users\\zhangrui
        build    VM 上 cargo build --release（15-40min），exe 部署到 C:\\Users\\zhangrui\\COMTool-Rust
        selftest VM 上跑 --selftest-smoke / --selftest-replay-raw4（headless，系统字体）
        shot     启动主程序，窗口区域 CopyFromScreen 截图（wgpu 失败自动切 glow 重试）
        all      依次全部
产物拉回到 /tmp/opencode/vm-rust-artifacts/。
"""
import os
import subprocess
import sys
import time

import paramiko

HOST = "172.16.66.163"
USER = "zhangrui"
REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
SRC = os.path.join(REPO, "comtool-rs")
TARBALL = "/tmp/comtool-rs-src.tgz"
REMOTE_HOME = r"D:\Users\zhangrui"
REMOTE_SRC = r"D:\Users\zhangrui\comtool-rs"
APPDIR = r"C:\Users\zhangrui\COMTool-Rust"
ART = "/tmp/opencode/vm-rust-artifacts"

PS1S = ("setup-vm-rust.ps1", "build-vm.ps1", "selftest-vm.ps1", "screenshot.ps1",
        "capture-app2.ps1")


def log(m):
    print(time.strftime("%H:%M:%S"), m, flush=True)


def main():
    steps_arg = sys.argv[1] if len(sys.argv) > 1 else "all"
    os.makedirs(ART, exist_ok=True)

    ssh = paramiko.SSHClient()
    ssh.set_missing_host_key_policy(paramiko.AutoAddPolicy())
    passw = subprocess.check_output(["/tmp/opencode/askpass-win.sh"]).decode().strip()
    ssh.connect(HOST, username=USER, password=passw, timeout=30)
    sftp = ssh.open_sftp()

    def run_cmd(cmd, t=1800, keep=None):
        """直接在默认 shell 执行，流式打印，返回 (rc, stdout, stderr)。"""
        chan = ssh.get_transport().open_session()
        chan.exec_command(cmd)
        stdout = chan.makefile("rb")
        stderr = chan.makefile_stderr("rb")
        out, err = [], []
        for raw in stdout:
            line = raw.decode("utf-8", "replace").rstrip()
            out.append(line)
            if keep is None or keep(line):
                log(line[:160])
        for raw in stderr:
            err.append(raw.decode("gbk", "replace").rstrip())
        rc = chan.recv_exit_status()
        if rc != 0 and err:
            log("STDERR: " + " | ".join(err)[:800])
        return rc, "\n".join(out), "\n".join(err)

    def run_ps1(name, t=1800, keep=None, args=()):
        cmd = "powershell -NoProfile -ExecutionPolicy Bypass -File " + \
            REMOTE_HOME + "\\" + name + (" " + " ".join(args) if args else "")
        return run_cmd(cmd, t=t, keep=keep)

    def upload_ps1():
        for n in PS1S:
            sftp.put(os.path.join(SRC, "deploy", n), REMOTE_HOME + "\\" + n)
        log("uploaded deploy ps1 x%d" % len(PS1S))

    def step_setup():
        rc, out, _ = run_ps1("setup-vm-rust.ps1", t=1800)
        if rc != 0 or "SETUP-DONE" not in out:
            log("SETUP FAILED rc=%d" % rc)
            sys.exit(1)
        log("setup OK")

    def step_source():
        log("packing source (exclude target)...")
        subprocess.run(["tar", "czf", TARBALL, "--exclude=target", "-C", REPO, "comtool-rs"],
                       check=True)
        sftp.put(TARBALL, REMOTE_HOME + r"\comtool-rs-src.tgz")
        log("uploaded %d KB" % (os.path.getsize(TARBALL) // 1024))
        # 保留 target/ 构建缓存：挪出→清源→解压→挪回（增量编译省时，M1 全量 40min）。
        ps = (
            "if (Test-Path 'D:\\Users\\zhangrui\\comtool-rs\\target') { "
            "Move-Item 'D:\\Users\\zhangrui\\comtool-rs\\target' "
            "'D:\\Users\\zhangrui\\comtool-rs-target-bak' -Force } ; "
            "Remove-Item -Recurse -Force 'D:\\Users\\zhangrui\\comtool-rs' "
            "-ErrorAction SilentlyContinue ; "
            "tar -xf 'D:\\Users\\zhangrui\\comtool-rs-src.tgz' -C 'D:\\Users\\zhangrui' ; "
            "if (Test-Path 'D:\\Users\\zhangrui\\comtool-rs-target-bak') { "
            "Move-Item 'D:\\Users\\zhangrui\\comtool-rs-target-bak' "
            "'D:\\Users\\zhangrui\\comtool-rs\\target' -Force } ; "
            "Test-Path 'D:\\Users\\zhangrui\\comtool-rs\\Cargo.toml'"
        )
        rc, out, _ = run_cmd('powershell -NoProfile -Command "%s"' % ps, t=600)
        if rc != 0 or out.strip().splitlines()[-1:] != ["True"]:
            log("EXTRACT FAILED rc=%d out=%r" % (rc, out[-300:]))
            sys.exit(1)
        log("source OK")

    def step_build():
        keep = lambda l: any(k in l for k in (
            "Compiling comtool", "error", "warning: `comtool",
            "Finished", "BUILD", "deployed", "build wall"))
        rc, out, _ = run_ps1("build-vm.ps1", t=7200, keep=keep)
        if rc != 0 or "BUILD-DONE" not in out:
            log("BUILD FAILED rc=%d（超 40min 则转 Linux 交叉编译路线）" % rc)
            fetch_logs()
            sys.exit(1)
        log("build OK")

    def step_selftest():
        rc, out, _ = run_ps1("selftest-vm.ps1", t=1200)
        if rc != 0 or "SELFTEST-DONE" not in out:
            log("SELFTEST FAILED rc=%d" % rc)
            fetch_logs()
            sys.exit(1)
        log("selftest OK")

    def fetch_shot():
        try:
            sftp.get(APPDIR + "\\comtool-rust-shot.png", os.path.join(ART, "comtool-rust-shot.png"))
            log("fetched comtool-rust-shot.png")
        except Exception as e:
            log("fetch shot failed: %s" % e)

    def step_shot():
        rc, out, _ = run_ps1("screenshot.ps1", t=300)
        log(out[-800:])
        fetch_shot()
        if rc != 0 or "SHOT-OK" not in out:
            log("wgpu 失败，fallback glow 重试...")
            rc, out, _ = run_ps1("screenshot.ps1", t=300, keep=None, args=("-Renderer", "glow"))
            log(out[-800:])
            fetch_shot()
            if rc != 0 or "SHOT-OK" not in out:
                log("SHOT FAILED (wgpu + glow 均失败)")
                fetch_logs()
                sys.exit(1)
        log("shot OK")

    def step_capture(args=()):
        rc, out, _ = run_ps1("capture-app2.ps1", t=600, keep=None, args=args)
        tag = ""
        if "-Tag" in args:
            tag = args[args.index("-Tag") + 1]
        # capture-app2.ps1 只把输出写进 vm-app2-<tag>.log，stdout 通常为空
        logname = "vm-app2-%s.log" % tag
        local_log = ""
        try:
            sftp.get("D:\\Users\\zhangrui\\" + logname, os.path.join(ART, logname))
            with open(os.path.join(ART, logname), encoding="utf-8", errors="replace") as f:
                local_log = f.read()
            log("fetched %s" % logname)
        except Exception as e:
            log("fetch %s failed: %s" % (logname, e))
        log(local_log[-400:])
        if rc != 0 or "APP2-DONE" not in local_log or "WINDOW-NOT-FOUND" in local_log:
            log("CAPTURE FAILED rc=%d" % rc)
            sys.exit(1)
        for state in ("initial", "resized", "maximized"):
            remote = "D:\\Users\\zhangrui\\vm-app2-%s%s.png" % (tag, state)
            local = os.path.join(ART, "vm-app2-%s%s.png" % (tag, state))
            try:
                sftp.get(remote, local)
                log("fetched %s" % os.path.basename(local))
            except Exception as e:
                log("fetch %s failed: %s" % (remote, e))
        try:
            sftp.get("D:\\Users\\zhangrui\\vm-app2-%s.log" % tag,
                     os.path.join(ART, "vm-app2-%s.log" % tag))
            log("fetched vm-app2-%s.log" % tag)
        except Exception:
            pass
        log("capture OK")

    def fetch_logs():
        for f in ("vm-rust-setup.log", "vm-rust-build.log", "vm-rust-selftest.log",
                  "vm-rust-shot.log", "raw4-cjk.png", "smoke.png"):
            for d in (REMOTE_HOME, APPDIR):
                try:
                    sftp.get(d + "\\" + f, os.path.join(ART, f))
                    log("fetched %s" % f)
                    break
                except Exception:
                    continue

    upload_ps1()
    t0 = time.time()
    if steps_arg == "capture":
        log("--- step: capture ---")
        step_capture(tuple(sys.argv[2:]))
    else:
        for s in ("setup", "source", "build", "selftest", "shot"):
            if steps_arg not in ("all", s):
                continue
            log("--- step: %s ---" % s)
            {"setup": step_setup, "source": step_source, "build": step_build,
             "selftest": step_selftest, "shot": step_shot}[s]()
    fetch_logs()
    log("ALL DONE in %ds" % int(time.time() - t0))
    ssh.close()


if __name__ == "__main__":
    main()
