//! Unit tests for GUI JSON theme loading and validation.

use mb_gui::theme::{GuiTheme, load_themes_from, theme_dirs};

#[test]
fn bundled_json_themes_load_cleanly() {
    let themes = load_themes_from(&theme_dirs());
    assert!(themes.len() >= 2, "expected at least 2 shipped themes");
    assert!(themes.iter().any(|t| t.name == "Obsidian Dark"));
    assert!(themes.iter().any(|t| t.name == "Emerald Light"));
}

#[test]
fn rejects_empty_theme_name() {
    let raw =
        r#"{"name":"  ","dark":true,"bg":[0,0,0],"panel":[1,1,1],"accent":[2,2,2],"text":[3,3,3]}"#;
    assert!(GuiTheme::parse(raw).is_err());
}
