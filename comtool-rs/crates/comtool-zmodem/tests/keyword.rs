use comtool_zmodem::keyword::KeywordHighlighter;

fn s(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn colors_error_and_success_with_sgr() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"error: failed\nsuccess\n"));
    assert!(out.contains("\x1b[38;2;255;107;107merror"));
    assert!(out.contains("\x1b[38;2;126;231;135msuccess"));
    assert!(out.contains("\x1b[39m"));
}

#[test]
fn explicit_ansi_foreground_wins() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"\x1b[31merror\x1b[0m error\n"));
    assert!(out.starts_with("\x1b[31merror\x1b[0m"));
    assert!(out.ends_with("\x1b[38;2;255;107;107merror\x1b[39m\n"));
}

#[test]
fn url_is_underlined_and_boolean_uses_group() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"see https://example.com and [ok] = false\n"));
    assert!(out.contains("\x1b[4mhttps://example.com\x1b[24m"));
    assert!(out.contains("\x1b[38;2;255;107;107mfalse\x1b[39m"));
}

#[test]
fn split_keyword_is_held_then_flushed() {
    let mut h = KeywordHighlighter::new();
    let first = h.transform(b"inf");
    assert!(first.is_empty(), "可能继续为 info，应暂存");
    assert!(h.has_pending());
    let second = s(&h.transform(b"o\n"));
    assert!(second.contains("\x1b[38;2;102;224;255minfo"));
    assert!(!h.has_pending());
}

#[test]
fn pending_is_released_by_flush() {
    let mut h = KeywordHighlighter::new();
    assert!(h.transform(b"i").is_empty());
    let out = s(&h.flush_pending());
    assert_eq!(out, "i");
    assert!(!h.has_pending());
}

#[test]
fn binary_and_invalid_utf8_pass_through() {
    let mut h = KeywordHighlighter::new();
    let raw = b"a\x00error";
    assert_eq!(h.transform(raw), raw.to_vec());
    let gbk = [0xff, 0xfe, b'e', b'r', b'r', b'o', b'r'];
    let out = h.transform(&gbk);
    assert_eq!(out, gbk.to_vec());
}

#[test]
fn escape_sequences_pass_through_untouched() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"\x1b]0;title\x07error\n"));
    assert!(out.starts_with("\x1b]0;title\x07"));
    assert!(out.contains("error"));
}

#[test]
fn long_plain_text_is_not_held() {
    let mut h = KeywordHighlighter::new();
    let text = b"the quick brown fox jumps over the lazy dog";
    let out = h.transform(text);
    assert_eq!(out, text);
}

#[test]
fn keywords_match_mixed_case_like_csharp_ignore_case() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"ERROR: Failed\nPermission denied\nConnected\n"));
    assert!(out.contains("\x1b[38;2;255;107;107mERROR"));
    assert!(out.contains("\x1b[38;2;255;107;107mFailed"));
    assert!(out.contains("\x1b[38;2;255;107;107mPermission denied"));
    assert!(out.contains("\x1b[38;2;126;231;135mConnected"));
}

#[test]
fn url_prefix_is_case_insensitive() {
    let mut h = KeywordHighlighter::new();
    let out = s(&h.transform(b"HTTPS://example.com/x\n"));
    assert!(out.contains("\x1b[4mHTTPS://example.com/x\x1b[24m"));
}
