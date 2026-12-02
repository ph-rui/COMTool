//! 子进程辅助：Unix 让子进程独立成组，停止时整组杀死（对齐 C#
//! `Process.Kill(entireProcessTree: true)`）。

use std::process::Command;

/// spawn 前调用：Unix 上让子进程成为新进程组组长，便于整组结束。
pub(crate) fn configure_child(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// 按进程号结束整棵进程树；进程已退出时静默忽略。
pub(crate) fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    #[cfg(unix)]
    {
        // 负进程号 = 进程组；`--` 防止把 -pid 当成选项。
        let _ = Command::new("kill")
            .args(["-9", "--", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}
