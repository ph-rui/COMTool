//! 键映射表驱动测试（xterm 序列）。

use comtool_term::keys::{Key, Modifiers, key_to_bytes};

fn m(shift: bool, alt: bool, ctrl: bool) -> Modifiers {
    Modifiers { shift, alt, ctrl }
}

fn b(s: &[u8]) -> Vec<u8> {
    s.to_vec()
}

#[test]
fn printable_and_basics() {
    assert_eq!(key_to_bytes(Key::Char('a'), m(false, false, false)), b"a");
    assert_eq!(key_to_bytes(Key::Char('A'), m(true, false, false)), b"A");
    assert_eq!(key_to_bytes(Key::Enter, Default::default()), vec![0x0d]);
    assert_eq!(key_to_bytes(Key::Backspace, Default::default()), vec![0x7f]);
    assert_eq!(key_to_bytes(Key::Tab, Default::default()), vec![0x09]);
    assert_eq!(key_to_bytes(Key::Esc, Default::default()), vec![0x1b]);
    assert_eq!(
        key_to_bytes(Key::Char('中'), Default::default()),
        "中".as_bytes().to_vec()
    );
}

#[test]
fn arrows() {
    assert_eq!(key_to_bytes(Key::Up, Default::default()), b"\x1b[A");
    assert_eq!(key_to_bytes(Key::Down, Default::default()), b"\x1b[B");
    assert_eq!(key_to_bytes(Key::Right, Default::default()), b"\x1b[C");
    assert_eq!(key_to_bytes(Key::Left, Default::default()), b"\x1b[D");
    assert_eq!(key_to_bytes(Key::Left, m(false, false, true)), b"\x1b[1;5D");
    assert_eq!(key_to_bytes(Key::Up, m(false, true, false)), b"\x1b[1;3A");
    assert_eq!(key_to_bytes(Key::Right, m(true, false, true)), b"\x1b[1;6C");
}

#[test]
fn navigation_keys() {
    assert_eq!(key_to_bytes(Key::Home, Default::default()), b"\x1b[H");
    assert_eq!(key_to_bytes(Key::End, Default::default()), b"\x1b[F");
    assert_eq!(key_to_bytes(Key::PageUp, Default::default()), b"\x1b[5~");
    assert_eq!(key_to_bytes(Key::PageDown, Default::default()), b"\x1b[6~");
    assert_eq!(key_to_bytes(Key::Delete, Default::default()), b"\x1b[3~");
    assert_eq!(key_to_bytes(Key::Insert, Default::default()), b"\x1b[2~");
    assert_eq!(key_to_bytes(Key::Home, m(false, false, true)), b"\x1b[1;5H");
}

#[test]
fn function_keys() {
    assert_eq!(key_to_bytes(Key::F(1), Default::default()), b"\x1bOP");
    assert_eq!(key_to_bytes(Key::F(2), Default::default()), b"\x1bOQ");
    assert_eq!(key_to_bytes(Key::F(3), Default::default()), b"\x1bOR");
    assert_eq!(key_to_bytes(Key::F(4), Default::default()), b"\x1bOS");
    assert_eq!(key_to_bytes(Key::F(5), Default::default()), b"\x1b[15~");
    assert_eq!(key_to_bytes(Key::F(6), Default::default()), b"\x1b[17~");
    assert_eq!(key_to_bytes(Key::F(12), Default::default()), b"\x1b[24~");
}

#[test]
fn ctrl_combos() {
    assert_eq!(key_to_bytes(Key::Ctrl('c'), Default::default()), vec![0x03]);
    assert_eq!(key_to_bytes(Key::Ctrl('l'), Default::default()), vec![0x0c]);
    assert_eq!(key_to_bytes(Key::Ctrl('z'), Default::default()), vec![0x1a]);
    assert_eq!(
        key_to_bytes(Key::Char('c'), m(false, false, true)),
        vec![0x03]
    );
    assert_eq!(
        key_to_bytes(Key::Char('['), m(false, false, true)),
        vec![0x1b]
    );
    assert_eq!(
        key_to_bytes(Key::Char(' '), m(false, false, true)),
        vec![0x00]
    );
}

#[test]
fn alt_prefix() {
    assert_eq!(
        key_to_bytes(Key::Char('k'), m(false, true, false)),
        vec![0x1b, b'k']
    );
    assert_eq!(
        key_to_bytes(Key::Enter, m(false, true, false)),
        vec![0x1b, 0x0d]
    );
}
