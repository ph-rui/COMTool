use comtool_core::AppConfig;

fn app(tag: &str, skin: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-theme-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, format!(r#"{{"skin":"{skin}","keep":1}}"#)).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (
        comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()),
        path,
    )
}

#[test]
fn set_skin_persists_and_preserves_unknown_keys() {
    let (mut app, path) = app("persist", "light");
    app.set_skin(comtool_app::theme::Skin::Dark);
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["skin"], "dark");
    assert_eq!(raw["keep"], 1);
    assert_eq!(app.cfg.skin, "dark");
    assert!(app.theme.visuals().dark_mode);
}

#[test]
fn app_starts_with_config_skin() {
    let (app, _) = app("start", "dark");
    assert!(app.theme.visuals().dark_mode);
}
