use comtool_core::AppConfig;
use comtool_term::HighlightScheme;

fn app(tag: &str, scheme: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-hl-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        format!(r#"{{"terminal":{{"syntaxHighlight":"{scheme}","fontSize":14.5}},"keep":1}}"#),
    )
    .unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()), path)
}

#[test]
fn startup_scheme_applies_to_new_tabs() {
    let (mut app, _) = app("start", "unix_shell");
    assert_eq!(app.highlight_scheme, HighlightScheme::UnixShell);
    let idx = app.new_tab_plain("t");
    assert_eq!(
        app.tabs[idx].term.highlight_scheme(),
        HighlightScheme::UnixShell
    );
}

#[test]
fn changing_scheme_persists_and_updates_tabs() {
    let (mut app, path) = app("set", "default");
    let idx = app.new_tab_plain("t");
    app.set_highlight_scheme(HighlightScheme::Sql);
    assert_eq!(app.tabs[idx].term.highlight_scheme(), HighlightScheme::Sql);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["terminal"]["syntaxHighlight"], "sql");
    assert_eq!(raw["terminal"]["fontSize"], 14.5);
    assert_eq!(raw["keep"], 1);
}

#[test]
fn menu_lists_six_schemes_without_per_line() {
    assert_eq!(
        HighlightScheme::MENU.map(HighlightScheme::key),
        [
            "default",
            "error_warning",
            "unix_shell",
            "cisco",
            "sql",
            "standard"
        ]
    );
}
