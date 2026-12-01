//! raw4 全量回放 golden 测试。
//!
//! golden 由 C# 侧 XTerm.NET 3.0.0 headless 回放同一 raw4 流生成
//! （golden-oracle，119x37），作为独立预言机，防 Rust 仿真自证。

use comtool_term::{EXPECTED_LEN, SPLIT_AT, Term, raw4_bytes};

fn replay_into(t: &mut Term, data: &[u8], from: usize, to: usize) {
    for chunk in data[from..to].chunks(4096) {
        t.write(chunk);
    }
}

#[test]
fn raw4_decodes_to_expected_length() {
    let d = raw4_bytes();
    assert_eq!(d.len(), EXPECTED_LEN);
}

#[test]
fn raw4_final_screen_matches_golden() {
    let mut t = Term::new(119, 37, 10000);
    let d = raw4_bytes();
    replay_into(&mut t, &d, 0, d.len());
    let lines = t.visible_text();
    let golden = include_str!("golden/raw4_final.txt");
    let expected: Vec<&str> = golden.lines().skip(1).map(|l| l[5..].trim_end()).collect();
    assert_eq!(lines.len(), expected.len(), "visible row count");
    for (i, (a, e)) in lines.iter().zip(expected.iter()).enumerate() {
        assert_eq!(a, e, "row {i} mismatch:\n actual: {a:?}\n expect: {e:?}");
    }
}

#[test]
fn resize_midstream_keeps_table_intact() {
    let mut t = Term::new(100, 37, 10000);
    let d = raw4_bytes();
    replay_into(&mut t, &d, 0, SPLIT_AT);
    t.resize(124, 37);
    assert_eq!(t.size(), (124, 37));
    replay_into(&mut t, &d, SPLIT_AT, d.len());
    let joined = t.visible_text().join("\n");
    for s in [
        "项目",
        "主机名",
        "内核",
        "架构",
        "发行版",
        "构建信息",
        "rk3588-buildroot",
        "Linux 6.1.141",
    ] {
        assert!(joined.contains(s), "midstream resize 后缺失内容: {s}");
    }
}

#[test]
fn wide_char_wrap_at_edge() {
    // 10 列：9 个 ASCII 填满前 9 列，第 10 列放不下宽字符 → 换行，不拆对
    let mut t = Term::new(10, 5, 10);
    t.write(b"123456789\xe4\xb8\xadab\r\n"); // "123456789中ab"
    let lines = t.visible_text();
    assert_eq!(lines[0], "123456789");
    assert_eq!(lines[1], "中ab");
}
