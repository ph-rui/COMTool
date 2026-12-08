//! 宏界面状态、热键规则与持久化（M4-WP5 Task 1）。

use comtool_app::macro_hotkey::{Hotkey, is_taken};
use comtool_app::macro_ui::default_recorded_name;
use comtool_app::macro_ui::{MacroConfirm, MacroConfirmKind, MacroNameDialog, NamePurpose};
use comtool_core::AppConfig;
use comtool_core::macros::{Macro, MacroStep};

fn app(tag: &str, body: &str) -> (comtool_app::app::ComtoolApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("comtool-macro-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, body).unwrap();
    let cfg = AppConfig::load(&path).unwrap();
    let fonts = comtool_term::FontSet::load_system().unwrap();
    (
        comtool_app::app::ComtoolApp::new(cfg, fonts, path.clone()),
        path,
    )
}

#[test]
fn crud_persists_and_preserves_unknown_fields() {
    let (mut app, path) = app(
        "crud",
        r#"{"macros":[{"id":"a","name":"old","steps":[{"kind":"text","text":"ls","future":1}],
            "text":"ls","appendEnter":true,"future":2}]}"#,
    );
    assert_eq!(app.macros.len(), 1);
    assert_eq!(app.macros[0].extra["future"], 2);

    let idx = app
        .add_macro("new", vec![MacroStep::Sleep { ms: 10 }], None)
        .unwrap();
    assert_eq!(app.macros[idx].name, "new");
    assert_eq!(app.macros[idx].hotkey, None);

    let dup = app.duplicate_macro(idx).unwrap();
    assert_eq!(app.macros[dup].name, "new (copy)");
    assert_ne!(app.macros[dup].id, app.macros[idx].id);
    assert_eq!(app.macros[dup].hotkey, None);

    assert!(app.rename_macro(dup, "  three  "));
    assert_eq!(app.macros[dup].name, "three");
    assert!(!app.rename_macro(dup, "   "));

    app.delete_macro(dup);
    assert_eq!(app.macros.len(), 2);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["macros"].as_array().unwrap().len(), 2);
    assert_eq!(raw["macros"][0]["future"], 2);
    assert_eq!(raw["macros"][1]["steps"][0]["kind"], "sleep");
    assert_eq!(raw["macros"][1]["steps"][0]["ms"], 10);
}

#[test]
fn hotkey_parse_format_and_reserved() {
    let parsed = Hotkey::parse("ctrl+shift+a").unwrap();
    assert_eq!(parsed.to_string(), "Ctrl+Shift+A");
    assert_eq!(Hotkey::parse("F5").unwrap().to_string(), "F5");
    assert_eq!(Hotkey::parse("<none>"), None);
    assert_eq!(Hotkey::parse("Ctrl+Shift"), None);

    let options = Hotkey::options();
    assert_eq!(options.len(), 61, "<none> + F5..F12 + 2×26");
    assert_eq!(options[0], "<none>");
    assert_eq!(options[1], "F5");
    assert!(options.contains(&"Ctrl+Alt+Z".to_string()));

    for reserved in ["Ctrl+Space", "F11", "Ctrl+W", "Ctrl+T", "Ctrl+N", "Ctrl+S"] {
        assert!(Hotkey::parse(reserved).unwrap().is_reserved(), "{reserved}");
    }
    for usable in ["F5", "F12", "Ctrl+Shift+A", "Ctrl+Alt+Z"] {
        assert!(!Hotkey::parse(usable).unwrap().is_reserved(), "{usable}");
    }
}

#[test]
fn hotkey_matches_egui_and_rejects_conflicts() {
    let h = Hotkey::parse("Ctrl+Shift+A").unwrap();
    let mods = egui::Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    assert!(h.matches_egui(egui::Key::A, &mods));
    assert!(!h.matches_egui(egui::Key::A, &egui::Modifiers::NONE));

    let a = Macro {
        id: "a".into(),
        name: "a".into(),
        hotkey: Some("F5".into()),
        ..Default::default()
    };
    let b = Macro {
        id: "b".into(),
        name: "b".into(),
        ..Default::default()
    };
    assert!(is_taken(&[a.clone(), b.clone()], "f5", None));
    assert!(!is_taken(&[a.clone(), b.clone()], "ctrl+shift+a", None));
    assert!(!is_taken(&[a.clone(), b], "F5", Some(0)));
}

#[test]
fn assign_hotkey_rejects_reserved_and_taken() {
    let (mut app, path) = app("hotkey", "{}");
    let a = app
        .add_macro("a", vec![MacroStep::Sleep { ms: 1 }], None)
        .unwrap();
    let b = app
        .add_macro("b", vec![MacroStep::Sleep { ms: 1 }], None)
        .unwrap();

    assert!(!app.assign_hotkey(a, Some("Ctrl+Space")));
    assert!(!app.assign_hotkey(a, Some("F11")));
    assert!(app.assign_hotkey(a, Some("f5")), "小写应归一化后接受");
    assert_eq!(app.macros[a].hotkey.as_deref(), Some("F5"));
    assert!(!app.assign_hotkey(b, Some("F5")), "同键冲突");
    assert!(app.assign_hotkey(b, Some("Ctrl+Shift+Z")));
    assert!(app.assign_hotkey(a, Some("<none>")));
    assert_eq!(app.macros[a].hotkey, None);

    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["macros"][0]["hotkey"], serde_json::Value::Null);
    assert_eq!(raw["macros"][1]["hotkey"], "Ctrl+Shift+Z");
}

#[test]
fn only_printable_text_is_recorded() {
    assert!(text_is_recordable("ls"));
    assert!(text_is_recordable("a\tb"), "含可打印字符即记录");
    assert!(text_is_recordable("\r"), "C# FeedText 保留 \\r");
    assert!(text_is_recordable("\t"), "C# FeedText 保留 \\t");
    assert!(
        text_is_recordable("\r\n"),
        "粘贴换行：\\r 保留、\\n 丢弃，整体仍记录"
    );
    assert!(!text_is_recordable("\n"), "仅 \\n 会被 recorder 丢弃");
    assert!(!text_is_recordable(""));
}

#[test]
fn record_key_name_maps_special_keys() {
    assert_eq!(record_key_name(egui::Key::Enter), Some("RETURN"));
    assert_eq!(record_key_name(egui::Key::Backspace), Some("BACKSPACE"));
    assert_eq!(record_key_name(egui::Key::ArrowUp), Some("UP"));
    assert_eq!(record_key_name(egui::Key::PageDown), Some("PAGEDOWN"));
    assert_eq!(record_key_name(egui::Key::F12), Some("F12"));
    assert_eq!(record_key_name(egui::Key::A), None);
    assert!(RECORDING_BANNER_TEXT.starts_with("● 正在录制新宏"));
}

#[test]
fn start_stop_recording_returns_steps_and_clears() {
    let (mut app, _) = app("rec", "{}");
    assert!(!app.start_recording(), "无 tab 不可录制");
    app.new_tab_plain("t");
    assert!(app.start_recording());
    assert!(app.is_recording());
    assert_eq!(app.recording_target(), Some(app.tabs[app.active].id));
    assert!(!app.start_recording(), "录制中不可重入");

    {
        let r = &mut app.macro_recording.as_mut().unwrap().recorder;
        r.feed_text("ls", 0);
        r.feed_key("RETURN", 10);
    }
    let steps = app.stop_recording_at(10).unwrap();
    assert_eq!(
        steps,
        vec![
            MacroStep::Text {
                text: "ls".into(),
                key_delay_ms: 0
            },
            MacroStep::Key {
                key: "RETURN".into()
            },
        ]
    );
    assert!(!app.is_recording());
}

#[test]
fn empty_recording_is_discarded() {
    let (mut app, _) = app("rec-empty", "{}");
    app.new_tab_plain("t");
    assert!(app.start_recording());
    assert_eq!(app.stop_recording_at(100), None);
    assert!(!app.is_recording());
}

use comtool_app::macro_ui::{
    MacroEditor, RECORDING_BANNER_TEXT, StepEditor, StepKind, record_key_name, text_is_recordable,
};

use comtool_app::macro_ui::MacroPopup;

#[test]
fn macro_execution_sends_to_captured_tab() {
    let (mut app, _) = app("run", "{}");
    let first = app.new_tab_plain("a");
    let idx = app
        .add_macro(
            "m",
            vec![MacroStep::Text {
                text: "hello".into(),
                key_delay_ms: 0,
            }],
            None,
        )
        .unwrap();
    app.active = first;
    assert!(app.start_macro_at(idx, 0));
    assert!(!app.start_macro_at(idx, 0), "执行中不可重入");

    let second = app.new_tab_plain("b");
    app.tick_macro_at(0);
    assert!(
        app.tabs[first]
            .term
            .visible_text()
            .join("")
            .contains("hello")
    );
    assert!(
        !app.tabs[second]
            .term
            .visible_text()
            .join("")
            .contains("hello")
    );
    assert!(app.macro_execution.is_none());
}

#[test]
fn popup_selection_wraps_and_take_closes() {
    let (mut app, _) = app("popup", "{}");
    app.add_macro("a", vec![MacroStep::Sleep { ms: 1 }], None);
    app.add_macro("b", vec![MacroStep::Sleep { ms: 1 }], None);
    app.macro_popup = Some(MacroPopup::default());
    assert_eq!(app.macro_popup_selected(), Some(0));
    app.macro_popup_move(1);
    assert_eq!(app.macro_popup_selected(), Some(1));
    app.macro_popup_move(1);
    assert_eq!(app.macro_popup_selected(), Some(0), "末尾循环");
    app.macro_popup_move(-1);
    assert_eq!(app.macro_popup_selected(), Some(1), "首个向前循环到末尾");
    assert_eq!(app.macro_popup_take(), Some(1));
    assert!(app.macro_popup.is_none());
}

#[test]
fn popup_does_not_open_without_macros() {
    let (mut app, _) = app("popup-empty", "{}");
    app.macro_popup_toggle();
    assert!(app.macro_popup.is_none());
}

#[test]
fn import_appends_suffix_until_unique() {
    let (mut app, _) = app("import", "{}");
    let text = "[Macros]\ndeploy=12:0:0:ls -l|258:13:0:RETURN|\n";
    let (n, warnings) = app.import_macros_text(text);
    assert_eq!((n, warnings.len()), (1, 0));
    assert_eq!(app.macros[0].name, "deploy");

    app.import_macros_text(text);
    assert_eq!(app.macros[1].name, "deploy (imported)");
    app.import_macros_text(text);
    assert_eq!(app.macros[2].name, "deploy (imported) (imported)");
}

#[test]
fn export_roundtrips_through_import() {
    let (mut app, _) = app("export", "{}");
    app.add_macro(
        "deploy",
        vec![
            MacroStep::Text {
                text: "make: all".into(),
                key_delay_ms: 12,
            },
            MacroStep::Key {
                key: "RETURN".into(),
            },
            MacroStep::Sleep { ms: 1200 },
        ],
        Some("F5"),
    );
    let text = app.export_macros_text();
    assert!(text.contains("deploy=12:12:0:make: all|258:13:0:RETURN|0:0:0:SLEEPEQUAL1200|"));
    assert!(text.contains("[MacrosHotkeys]"));

    let parsed = comtool_core::macros::parse_macros(&text);
    assert_eq!(parsed.macros[0].steps, app.macros[0].steps);
}

#[test]
fn name_dialog_trims_and_delete_confirms() {
    let dialog = MacroNameDialog {
        value: "  new name  ".into(),
        purpose: NamePurpose::Rename("macro-id".into()),
    };
    assert_eq!(dialog.take_trimmed().as_deref(), Some("new name"));

    let (mut app, _) = app("delete", "{}");
    app.add_macro("one", vec![MacroStep::Sleep { ms: 1 }], None);
    let id = app.macros[0].id.clone();
    app.request_delete(0);
    assert!(matches!(
        app.macro_confirm.as_ref(),
        Some(MacroConfirm { kind: MacroConfirmKind::Delete(got) }) if got == &id
    ));
    app.confirm_delete();
    assert!(app.macros.is_empty());
}

fn sample_macro(steps: Vec<MacroStep>) -> Macro {
    Macro {
        id: "id".into(),
        name: "m".into(),
        steps,
        hotkey: Some("F5".into()),
        ..Default::default()
    }
}

#[test]
fn editor_works_on_copy_and_cancel_keeps_original() {
    let original = sample_macro(vec![
        MacroStep::Text {
            text: "ls".into(),
            key_delay_ms: 0,
        },
        MacroStep::Key {
            key: "RETURN".into(),
        },
    ]);
    let mut editor = MacroEditor::open(&original);
    assert_eq!(editor.name, "m");
    assert_eq!(editor.hotkey.as_deref(), Some("F5"));
    assert_eq!(editor.selected, Some(0));

    editor.delete_selected();
    assert_eq!(editor.steps.len(), 1);
    assert_eq!(
        editor.steps[0],
        MacroStep::Key {
            key: "RETURN".into()
        }
    );
    assert_eq!(editor.selected, Some(0));

    editor.insert_step(1, MacroStep::Sleep { ms: 5 });
    assert_eq!(editor.steps.len(), 2);
    editor.selected = Some(1);
    editor.replace_selected(MacroStep::Key { key: "TAB".into() });
    assert_eq!(editor.steps[1], MacroStep::Key { key: "TAB".into() });
    assert_eq!(original.steps.len(), 2, "原宏不得被修改");
}

#[test]
fn step_editor_defaults_and_maps_each_kind() {
    let fresh = StepEditor::new(None, 0);
    assert_eq!(fresh.kind, StepKind::Text);
    assert_eq!(
        fresh.to_step(),
        MacroStep::Text {
            text: String::new(),
            key_delay_ms: 0
        }
    );

    let key = StepEditor::new(Some(&MacroStep::Key { key: "F12".into() }), 0);
    assert_eq!(key.kind, StepKind::Key);
    assert_eq!(key.key, "F12");

    let sleep = StepEditor::new(Some(&MacroStep::Sleep { ms: 600_000 }), 0);
    assert_eq!(sleep.to_step(), MacroStep::Sleep { ms: 600_000 });

    let wait = StepEditor::new(
        Some(&MacroStep::Wait {
            pattern: "done*".into(),
            timeout_ms: 500,
        }),
        0,
    );
    assert_eq!(wait.kind, StepKind::Wait);
    assert_eq!(wait.pattern, "done*");
    assert_eq!(
        wait.to_step(),
        MacroStep::Wait {
            pattern: "done*".into(),
            timeout_ms: 30_000
        },
        "步骤对话框不提供超时输入，确定时回默认 30 s"
    );
}

#[test]
fn step_editor_clamps_ranges_like_cs() {
    let mut t = StepEditor::new(None, 0);
    t.key_delay_ms = 999_999;
    assert_eq!(
        t.to_step(),
        MacroStep::Text {
            text: String::new(),
            key_delay_ms: 5000
        }
    );
    let mut s = StepEditor::new(None, 0);
    s.kind = StepKind::Sleep;
    s.sleep_ms = 10;
    assert_eq!(s.to_step(), MacroStep::Sleep { ms: 10 });
    // 越界值钳制到 0–600_000（DragValue 范围外的回退路径）。
    s.sleep_ms = u32::MAX;
    assert_eq!(s.to_step(), MacroStep::Sleep { ms: 600_000 });
}

#[test]
fn default_recorded_name_uses_first_text_line() {
    assert_eq!(
        default_recorded_name(&[MacroStep::Text {
            text: "  ls -l \npwd".into(),
            key_delay_ms: 0
        }]),
        "ls -l"
    );
    assert_eq!(
        default_recorded_name(&[MacroStep::Key {
            key: "RETURN".into()
        }]),
        "RETURN"
    );
    assert_eq!(default_recorded_name(&[]), "Macro");
}

#[test]
fn macro_dialogs_disable_terminal_input() {
    let (mut app, _path) = app("modal", "{}");
    assert!(!app.macro_modal_open());
    app.macro_name_dialog = Some(MacroNameDialog {
        value: "demo".into(),
        purpose: NamePurpose::SaveRecording(Vec::new()),
    });
    assert!(app.macro_modal_open());
    app.macro_name_dialog = None;
    app.macro_info = Some(comtool_app::macro_ui::MacroInfoDialog {
        title: "导出宏".into(),
        message: "w".into(),
        kind: comtool_app::macro_ui::InfoKind::Info,
    });
    assert!(app.macro_modal_open());
    app.macro_info = None;
    assert!(!app.macro_modal_open());
}

#[test]
fn keyboard_captured_covers_about_save_prompt_and_find() {
    let (mut app, _) = app("keyboard-captured", "{}");
    assert!(!app.keyboard_captured());
    app.about_open = true;
    assert!(app.keyboard_captured(), "About 打开时不得把按键送进终端");
    app.about_open = false;
    app.monitor.save_prompt = Some("x".into());
    assert!(
        app.keyboard_captured(),
        "保存路径框打开时不得把按键送进终端"
    );
    app.monitor.save_prompt = None;
    app.find.open = true;
    assert!(app.keyboard_captured());
    app.find.open = false;
    assert!(!app.keyboard_captured());
}

#[test]
fn editor_writes_back_by_id_after_list_changes() {
    let (mut app, _) = app("editor-id", "{}");
    let idx = app
        .add_macro("target", vec![MacroStep::Sleep { ms: 1 }], None)
        .unwrap();
    let target_id = app.macros[idx].id.clone();
    app.request_edit(idx);
    // 对话框打开期间列表插入别的宏，下标随之变化。
    app.macros.insert(
        0,
        Macro {
            id: "other".into(),
            name: "other".into(),
            steps: vec![MacroStep::Sleep { ms: 2 }],
            ..Default::default()
        },
    );
    app.macro_editor.as_mut().unwrap().steps = vec![MacroStep::Key {
        key: "RETURN".into(),
    }];
    app.apply_editor();

    let target = app.macros.iter().find(|m| m.id == target_id).unwrap();
    assert_eq!(
        target.steps,
        vec![MacroStep::Key {
            key: "RETURN".into()
        }]
    );
    let other = app.macros.iter().find(|m| m.id == "other").unwrap();
    assert_eq!(other.steps, vec![MacroStep::Sleep { ms: 2 }]);
}

#[test]
fn step_editor_writes_to_its_own_row_not_current_selection() {
    let original = sample_macro(vec![MacroStep::Sleep { ms: 1 }, MacroStep::Sleep { ms: 2 }]);
    let mut editor = MacroEditor::open(&original);
    // 列表选中第 1 行，但步骤对话框正在编辑第 0 行。
    editor.selected = Some(1);
    let mut se = StepEditor::new(original.steps.first(), 0);
    se.kind = StepKind::Key;
    se.key = "TAB".into();
    editor.apply_step_editor(se);

    assert_eq!(editor.steps[0], MacroStep::Key { key: "TAB".into() });
    assert_eq!(editor.steps[1], MacroStep::Sleep { ms: 2 });
}

#[test]
fn closing_recorded_tab_stops_and_offers_save() {
    let (mut app, _) = app("close-recorded", "{}");
    let idx = app.new_tab_plain("t");
    app.active = idx;
    assert!(app.start_recording());
    app.macro_recording
        .as_mut()
        .unwrap()
        .recorder
        .feed_text("ls", 0);
    app.close_tab(idx);
    assert!(!app.is_recording(), "关闭录制目标 tab 必须停止录制");
    assert!(app.macro_name_dialog.is_some(), "停止后应进入命名保存");
}

#[test]
fn macro_popup_runs_only_on_double_click() {
    // 用户要求：顶部 Ctrl+Space 宏弹层单击只选中，双击才执行（Enter 仍执行）。
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};

    let (mut app, _) = app("popup-dblclick", "{}");
    app.new_tab_plain("t");
    app.add_macro(
        "one",
        vec![MacroStep::Text {
            text: "x".into(),
            key_delay_ms: 0,
        }],
        None,
    );
    let ctx = egui::Context::default();
    comtool_app::fonts::install_ui_fonts(
        &ctx,
        &comtool_term::FontSet::load_system().expect("字体加载失败"),
    );
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 716.0));
    // 弹层居中，只有一行宏时该行大致落在屏幕中心。
    let pos = screen.center();
    let draw = |app: &mut comtool_app::app::ComtoolApp, events: Vec<Event>, time: f64| {
        let input = RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            comtool_app::macro_ui::draw_macro_popup(app, ui.ctx());
        });
        output.textures_delta.clear();
    };
    let press = || {
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]
    };
    let release = || {
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]
    };

    app.macro_popup = Some(MacroPopup::default());
    draw(&mut app, vec![Event::PointerMoved(pos)], 1.0);
    draw(&mut app, press(), 1.1);
    draw(&mut app, release(), 1.2);
    assert!(app.macro_popup.is_some(), "单击后弹层应保持打开");
    assert!(
        app.macro_execution.is_none(),
        "单击只选中，不应执行宏（当前要求双击执行）"
    );

    // 拉开时间间隔，避免与上一次点击合并成双击。
    draw(&mut app, press(), 2.0);
    draw(&mut app, release(), 2.05);
    draw(&mut app, press(), 2.1);
    draw(&mut app, release(), 2.15);
    assert!(app.macro_popup.is_none(), "双击执行后弹层关闭");
    assert!(app.macro_execution.is_some(), "双击应启动宏回放");
}
