//! 终端对 PTY 查询的应答：Windows ConPTY 启动 shell 前发 `ESC[6n`，
//! 阻塞等待 `ESC[{row};{col}R`，不应答则子进程不产生输出。

use comtool_term::Term;

fn reply(term: &Term) -> String {
    String::from_utf8(term.take_pty_writes()).unwrap()
}

#[test]
fn cursor_position_report() {
    let mut t = Term::new(20, 4, 100);
    assert_eq!(reply(&t), "", "无查询时无应答");
    t.write(b"\x1b[6n");
    assert_eq!(reply(&t), "\x1b[1;1R");
    assert_eq!(reply(&t), "", "应答取走后清空");

    t.write(b"abc\x1b[6n");
    assert_eq!(reply(&t), "\x1b[1;4R", "光标列随写入推进");

    t.write(b"\r\n\x1b[6n");
    assert_eq!(reply(&t), "\x1b[2;1R");
}

#[test]
fn device_status_report() {
    let mut t = Term::new(20, 4, 100);
    t.write(b"\x1b[5n");
    assert_eq!(reply(&t), "\x1b[0n", "ESC[5n 回 OK");
}
