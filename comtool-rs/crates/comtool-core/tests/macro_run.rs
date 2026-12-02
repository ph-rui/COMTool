//! 宏回放状态机与通配符（M4-WP4 Task 5）。

use comtool_core::macros::{
    Macro, MacroRun, MacroRunState, MacroSink, MacroStep, output_matches,
};

struct FakeSink {
    sent: String,
    output: String,
}

impl MacroSink for FakeSink {
    fn send_text(&mut self, text: &str) {
        self.sent.push_str(text);
    }
    fn capture_output(&self) -> String {
        self.output.clone()
    }
}

fn mac(steps: Vec<MacroStep>) -> Macro {
    Macro {
        id: "i".into(),
        name: "m".into(),
        steps,
        hotkey: None,
        ..Default::default()
    }
}

#[test]
fn zero_delay_text_and_keys_send_in_one_tick() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(
        &mac(vec![
            MacroStep::Text { text: "ls -l".into(), key_delay_ms: 0 },
            MacroStep::Key { key: "RETURN".into() },
        ]),
        0,
    );
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Completed);
    assert_eq!(sink.sent, "ls -l\r");
}

#[test]
fn delayed_text_sends_one_char_per_interval() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(
        &mac(vec![MacroStep::Text { text: "ab".into(), key_delay_ms: 100 }]),
        0,
    );
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Running);
    assert_eq!(sink.sent, "a");
    assert_eq!(run.tick(50, &mut sink), MacroRunState::Running);
    assert_eq!(sink.sent, "a");
    assert_eq!(run.tick(100, &mut sink), MacroRunState::Running);
    assert_eq!(sink.sent, "ab");
    assert_eq!(run.tick(200, &mut sink), MacroRunState::Completed);
}

#[test]
fn sleep_waits_until_deadline() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(&mac(vec![MacroStep::Sleep { ms: 500 }]), 0);
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Running);
    assert_eq!(run.tick(499, &mut sink), MacroRunState::Running);
    assert_eq!(run.tick(500, &mut sink), MacroRunState::Completed);
}

#[test]
fn wait_matches_or_times_out_and_continues() {
    // 命中后立即继续后续步骤
    let mut sink = FakeSink { sent: String::new(), output: "READY".into() };
    let mut run = MacroRun::new(
        &mac(vec![
            MacroStep::Wait { pattern: "ready".into(), timeout_ms: 1000 },
            MacroStep::Text { text: "next".into(), key_delay_ms: 0 },
        ]),
        0,
    );
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Completed);
    assert_eq!(sink.sent, "next", "命中后继续发送后续步骤");

    // 超时后跳过并继续（无后续步骤即结束）
    let mut sink = FakeSink { sent: String::new(), output: "nope".into() };
    let mut run =
        MacroRun::new(&mac(vec![MacroStep::Wait { pattern: "ready".into(), timeout_ms: 100 }]), 0);
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Running);
    assert_eq!(run.tick(100, &mut sink), MacroRunState::Completed);
}

#[test]
fn cancel_stops_before_next_step() {
    let mut sink = FakeSink { sent: String::new(), output: String::new() };
    let mut run = MacroRun::new(&mac(vec![MacroStep::Sleep { ms: 1000 }]), 0);
    run.cancel();
    assert_eq!(run.tick(0, &mut sink), MacroRunState::Cancelled);
}

#[test]
fn wildcard_matching_matches_csharp_semantics() {
    assert!(output_matches("build DONE.", "done"));
    assert!(output_matches("abc123xyz", "abc*xyz"));
    assert!(output_matches("aXb", "a?b"));
    assert!(output_matches("header\nabc123xyz", "abc*xyz"), "同一行内命中");
    assert!(!output_matches("abc\nxyz", "abc*xyz"), "通配符不跨行（C# 正则默认不跨行）");
    assert!(output_matches("abc\nxyz", "abc"), "无通配符仍按整段子串包含");
    assert!(!output_matches("abc", "def"));
    assert!(!output_matches("", "x"));
}
