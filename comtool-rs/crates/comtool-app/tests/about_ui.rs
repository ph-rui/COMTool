#[test]
fn about_links_and_copy_match_csharp() {
    let links = comtool_app::about::LINKS;
    assert_eq!(links.len(), 5);
    assert_eq!(links[0], ("GitHub", "https://github.com/Neutree/COMTool"));
    assert_eq!(links[1].0, "Releases");
    assert_eq!(links[2].0, "Issues");
    assert_eq!(links[3].0, "LGPL-3.0");
    assert_eq!(links[4].0, "Donate");
    assert_eq!(comtool_app::about::TAGLINE_LINES.len(), 3);
    assert_eq!(comtool_app::about::CONFIG_PATH_PREFIX, "Config path:");
    assert_eq!(comtool_app::about::LICENSE_LINE, "License: LGPL-3.0");
}
