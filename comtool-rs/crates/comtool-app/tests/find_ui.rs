use comtool_app::find_ui::{FindState, MAX_SEARCH_HITS};

fn term_with(lines: &[&str]) -> comtool_term::Term {
    let mut t = comtool_term::Term::new(20, 4, 100);
    for line in lines {
        t.write(format!("{line}\r\n").as_bytes());
    }
    t
}

#[test]
fn refresh_locates_first_hit_and_counts() {
    let mut term = term_with(&["error here", "all good", "ERROR again"]);
    let mut f = FindState::default();
    f.open();
    f.query = "error".into();
    f.refresh(&mut term);
    assert_eq!(f.hits.len(), 2);
    assert_eq!(f.current, Some(0));
    assert_eq!(f.count_text(), "1/2");
    assert!(!f.truncated);
}

#[test]
fn next_and_previous_wrap() {
    let mut term = term_with(&["x", "hit", "y", "hit"]);
    let mut f = FindState::default();
    f.open();
    f.query = "hit".into();
    f.refresh(&mut term);
    assert_eq!(f.current, Some(0));
    f.next(&mut term);
    assert_eq!(f.current, Some(1));
    f.next(&mut term);
    assert_eq!(f.current, Some(0), "末尾循环到首个");
    f.previous(&mut term);
    assert_eq!(f.current, Some(1), "首个循环到末尾");
}

#[test]
fn truncation_appends_plus_and_empty_query_clears() {
    let mut term = term_with(&["hit", "hit", "hit"]);
    let mut f = FindState::default();
    f.open();
    f.query = "hit".into();
    f.hits = vec![];
    f.truncated = true;
    f.current = Some(0);
    // truncated 由 refresh 决定；此处直接验证格式。
    f.hits = vec![comtool_term::SearchMatch {
        line: 0,
        start: 0,
        end: 3,
    }];
    assert_eq!(f.count_text(), "1/1+");

    f.query.clear();
    f.refresh(&mut term);
    assert!(f.hits.is_empty());
    assert_eq!(f.current, None);
    assert_eq!(f.count_text(), "", "空查询不显示计数（C# 同）");

    f.query = "zzz".into();
    f.refresh(&mut term);
    assert_eq!(f.count_text(), "0/0", "有查询无命中显示 0/0");
}

#[test]
fn limit_is_csharp_constant() {
    assert_eq!(MAX_SEARCH_HITS, 10_000);
}
