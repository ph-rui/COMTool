#!/usr/bin/env python3
"""T10: VM（172.16.66.163）原生构建 + 渲染验证编排（paramiko）。

用法:
  python3 tools/vm-rust-deploy.py [step|all]
  step: setup    核验 rust 工具链 + 配置 cargo rsproxy 镜像（static.crates.io 在 VM 不可达）
        source   上传 comtool-rs 源码（tar.gz，排除 target/）并解压到 D:\\Users\\zhangrui
        build    VM 上 cargo build --release（15-40min），exe 部署到 C:\\Users\\zhangrui\\COMTool-Rust
        selftest VM 上跑 --selftest-smoke / --selftest-replay-raw4（headless，系统字体）
        shot     启动主程序，窗口区域 CopyFromScreen 截图（wgpu 失败自动切 glow 重试）
        wp6      M3-WP6：网络扫描仪 + 端口扫描仪各截一张图
        wp7      M3-WP7：SSH/SFTP 与 Telnet 服务端截图 + 外部客户端验收
        wp8      M3-WP8：Cron/NFS/VNC/Iperf 四面板截图 + iperf3 实测
        all      依次全部
产物拉回到 /tmp/opencode/vm-rust-artifacts/。
"""
import io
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
        "capture-app2.ps1", "capture-wp6.ps1", "capture-wp7.ps1", "capture-wp8.ps1")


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
        # 始终打印 stderr（PS -File 出错时退出码可能仍为 0，不能只看 rc）
        if err:
            log("STDERR: " + " | ".join(err)[:1500])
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
        prefix = "vm-app2-" + (tag + "-" if tag else "")
        # capture-app2.ps1 只把输出写进 <prefix>log，stdout 通常为空
        logname = prefix + "log"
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
            remote = "D:\\Users\\zhangrui\\" + prefix + state + ".png"
            local = os.path.join(ART, prefix + state + ".png")
            try:
                sftp.get(remote, local)
                log("fetched %s" % os.path.basename(local))
            except Exception as e:
                log("fetch %s failed: %s" % (remote, e))
        log("capture OK")

    def step_wp6():
        # Screenshots need the interactive desktop (session 1); the SSH session
        # runs in session 0 where the GPU surface cannot be created. Reuse the
        # WP5 pattern: an interactive task run as zhangrui via schtasks.
        task = "COMToolWp6"
        tr = ("powershell -NoProfile -ExecutionPolicy Bypass -File "
              + REMOTE_HOME + r"\capture-wp6.ps1")
        run_cmd('schtasks /delete /tn %s /f' % task, t=60)
        rc, out, err = run_cmd(
            'schtasks /create /tn %s /tr "%s" /sc once /st 23:59 /ru zhangrui /it /f'
            % (task, tr), t=120)
        if rc != 0:
            log("schtasks create failed rc=%d: %s" % (rc, err[-300:]))
            sys.exit(1)
        rc, out, err = run_cmd('schtasks /run /tn %s' % task, t=120)
        if rc != 0:
            log("schtasks run failed rc=%d: %s" % (rc, err[-300:]))
            sys.exit(1)

        remote_log = REMOTE_HOME + r"\vm-wp6-log"
        local_log = ""
        deadline = time.time() + 300
        while time.time() < deadline:
            time.sleep(3)
            try:
                sftp.get(remote_log, os.path.join(ART, "vm-wp6-log"))
            except Exception:
                continue
            with open(os.path.join(ART, "vm-wp6-log"), encoding="utf-8", errors="replace") as f:
                local_log = f.read()
            if "WP6-DONE" in local_log:
                break
        run_cmd('schtasks /delete /tn %s /f' % task, t=60)
        log(local_log[-1500:])
        if "WP6-DONE" not in local_log or "WP6-FAIL" in local_log or "WP6-ERROR" in local_log:
            log("WP6 CAPTURE FAILED")
            sys.exit(1)
        for name in ("wp6-netscan", "wp6-portscan"):
            remote = REMOTE_HOME + "\\" + name + ".png"
            local = os.path.join(ART, name + ".png")
            sftp.get(remote, local)
            log("fetched %s (%d KB)" % (name + ".png", os.path.getsize(local) // 1024))
        log("wp6 OK")

    def step_wp7():
        # Same interactive-task pattern as WP6: the window and OpenGL surface
        # only exist in session 1, while this script runs in session 0.
        task = "COMToolWp7"
        tr = ("powershell -NoProfile -ExecutionPolicy Bypass -File "
              + REMOTE_HOME + r"\capture-wp7.ps1")
        run_cmd('schtasks /delete /tn %s /f' % task, t=60)
        rc, out, err = run_cmd(
            'schtasks /create /tn %s /tr "%s" /sc once /st 23:59 /ru zhangrui /it /f'
            % (task, tr), t=120)
        if rc != 0:
            log("schtasks create failed rc=%d: %s" % (rc, err[-300:]))
            sys.exit(1)
        rc, out, err = run_cmd('schtasks /run /tn %s' % task, t=120)
        if rc != 0:
            log("schtasks run failed rc=%d: %s" % (rc, err[-300:]))
            sys.exit(1)

        remote_log = REMOTE_HOME + r"\vm-wp7-log"
        local_log = os.path.join(ART, "vm-wp7-log")

        def read_log():
            try:
                sftp.get(remote_log, local_log)
            except Exception:
                return ""
            with open(local_log, encoding="utf-8", errors="replace") as f:
                return f.read()

        deadline = time.time() + 180
        current = ""
        while time.time() < deadline:
            time.sleep(3)
            current = read_log()
            if "WP7-SSH-READY" in current or "WP7-DONE" in current:
                break
        if "WP7-SSH-READY" not in current:
            run_cmd('schtasks /delete /tn %s /f' % task, t=60)
            log(current[-1500:])
            log("WP7 SSH not ready")
            sys.exit(1)
        log("ssh server ready; driving SFTP client on 2222")

        # Independent client: paramiko against the Rust server, any password.
        import paramiko as _paramiko
        outer = _paramiko.SSHClient()
        outer.set_missing_host_key_policy(_paramiko.AutoAddPolicy())
        try:
            outer.connect(HOST, port=2222, username=USER, password="comtool-any",
                          timeout=20, allow_agent=False, look_for_keys=False)
            osftp = outer.open_sftp()
            home = osftp.normalize(".")
            log("sftp home=%s" % home)
            payload = ("comtool wp7 sftp %d" % int(time.time())).encode()
            remote_file = "/wp7-sftp-test.txt"
            osftp.putfo(io.BytesIO(payload), remote_file)
            with osftp.open(remote_file, "rb") as f:
                back = f.read()
            if back != payload:
                raise RuntimeError("sftp roundtrip mismatch: %r" % back)
            names = osftp.listdir(home)
            log("sftp listing (%d entries): %s" % (len(names), ", ".join(names[:10])))
            osftp.remove(remote_file)
            osftp.close()
        except Exception as e:
            run_cmd('schtasks /delete /tn %s /f' % task, t=60)
            log("SFTP CLIENT FAILED: %s" % e)
            sys.exit(1)
        finally:
            outer.close()

        run_cmd('echo done > ' + REMOTE_HOME + r"\wp7-hold-done", t=60)

        deadline = time.time() + 300
        current = ""
        while time.time() < deadline:
            time.sleep(3)
            current = read_log()
            if "WP7-DONE" in current:
                break
        run_cmd('schtasks /delete /tn %s /f' % task, t=60)
        log(current[-2000:])
        if "WP7-DONE" not in current or "WP7-FAIL" in current or "WP7-ERROR" in current:
            log("WP7 CAPTURE FAILED")
            sys.exit(1)
        for name in ("wp7-ssh", "wp7-telnet"):
            remote = REMOTE_HOME + "\\" + name + ".png"
            local = os.path.join(ART, name + ".png")
            sftp.get(remote, local)
            log("fetched %s (%d KB)" % (name + ".png", os.path.getsize(local) // 1024))
        log("wp7 OK")

    def step_wp8():
        # Same interactive-task pattern as WP6/WP7. The firewall rule lets the
        # Linux iperf3 client reach the VM's 5201; it is removed on every exit.
        task = "COMToolWp8"
        rule = "COMToolWp8Iperf"
        tr = ("powershell -NoProfile -ExecutionPolicy Bypass -File "
              + REMOTE_HOME + r"\capture-wp8.ps1")
        remote_log = REMOTE_HOME + r"\vm-wp8-log"
        local_log = os.path.join(ART, "vm-wp8-log")

        def cleanup():
            run_cmd('schtasks /delete /tn %s /f' % task, t=60)
            run_cmd('netsh advfirewall firewall delete rule name=%s' % rule, t=60)

        def read_log():
            try:
                sftp.get(remote_log, local_log)
            except Exception:
                return ""
            with open(local_log, encoding="utf-8", errors="replace") as f:
                return f.read()

        cleanup()
        rc, out, err = run_cmd(
            'netsh advfirewall firewall add rule name=%s dir=in action=allow '
            'protocol=TCP localport=5201' % rule, t=60)
        if rc != 0:
            log("firewall rule failed rc=%d: %s" % (rc, err[-300:]))
            cleanup()
            sys.exit(1)

        rc, out, err = run_cmd(
            'schtasks /create /tn %s /tr "%s" /sc once /st 23:59 /ru zhangrui /it /f'
            % (task, tr), t=120)
        if rc != 0:
            log("schtasks create failed rc=%d: %s" % (rc, err[-300:]))
            cleanup()
            sys.exit(1)
        rc, out, err = run_cmd('schtasks /run /tn %s' % task, t=120)
        if rc != 0:
            log("schtasks run failed rc=%d: %s" % (rc, err[-300:]))
            cleanup()
            sys.exit(1)

        current = ""
        deadline = time.time() + 420
        while time.time() < deadline:
            time.sleep(3)
            current = read_log()
            if "WP8-IPERF-READY" in current or "WP8-DONE" in current:
                break
        if "WP8-IPERF-READY" not in current:
            cleanup()
            log(current[-2000:])
            log("WP8 iperf server not ready")
            sys.exit(1)
        log("iperf server ready; running iperf3 client on 5201")

        client_out = ""
        try:
            client = subprocess.run(
                ["iperf3", "-c", HOST, "-p", "5201", "-t", "2"],
                capture_output=True, text=True, timeout=60)
            client_out = (client.stdout or "") + (client.stderr or "")
        except Exception as e:
            client_out = "iperf3 client failed: %s" % e
        log(client_out[-2000:])
        receiver = [line for line in client_out.splitlines() if "receiver" in line]
        if not receiver:
            log("IPERF CLIENT: no receiver summary line")

        # Release the capture script even when the client failed, so it still
        # writes the screenshot and the final marker.
        run_cmd('echo done > ' + REMOTE_HOME + r"\wp8-hold-done", t=60)

        current = ""
        deadline = time.time() + 420
        while time.time() < deadline:
            time.sleep(3)
            current = read_log()
            if "WP8-DONE" in current:
                break
        cleanup()
        log(current[-2500:])
        capture_ok = ("WP8-DONE" in current
                      and "WP8-FAIL" not in current
                      and "WP8-ERROR" not in current)

        rc, out, err = run_cmd('type ' + REMOTE_HOME + r'\wp8-cron-ok.txt', t=60)
        cron_ok = "wp8-cron-ok" in out
        if not cron_ok:
            log("cron output file missing or unexpected: %r" % out[-200:])

        if not capture_ok or not receiver or not cron_ok:
            log("WP8 FAILED capture_ok=%s receiver=%s cron_ok=%s"
                % (capture_ok, bool(receiver), cron_ok))
            sys.exit(1)

        for name in ("wp8-cron", "wp8-nfs", "wp8-vnc", "wp8-iperf"):
            remote = REMOTE_HOME + "\\" + name + ".png"
            local = os.path.join(ART, name + ".png")
            sftp.get(remote, local)
            log("fetched %s (%d KB)" % (name + ".png", os.path.getsize(local) // 1024))
        log("wp8 OK")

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
    elif steps_arg == "wp6":
        log("--- step: wp6 ---")
        step_wp6()
    elif steps_arg == "wp7":
        log("--- step: wp7 ---")
        step_wp7()
    elif steps_arg == "wp8":
        log("--- step: wp8 ---")
        step_wp8()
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
