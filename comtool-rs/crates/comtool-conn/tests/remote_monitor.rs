use comtool_conn::remote_monitor::{
    MonitorOptions, MonitorSnapshot, cpu_delta, format_uptime, net_rate, parse_dump,
};

const SAMPLE: &str = "MON_HOST=box\n\
MON_CPU=cpu  10 0 5 80 5 0 0 0 0 0\n\
MON_MEM=MemTotal: 8000000 kB|MemAvailable: 6000000 kB|\n\
MON_UP=93784.12 100.0\n\
MON_NET=1000 2000\n\
MON_DF=12% /mnt/my disk|80% /|";

#[test]
fn parses_all_sections_and_keeps_mount_spaces() {
    let d = parse_dump(SAMPLE);
    assert_eq!(d.host.as_deref(), Some("box"));
    assert_eq!(d.cpu, Some((85, 100)));
    assert_eq!(d.mem, Some((8_000_000, 2_000_000)));
    assert_eq!(d.net, Some((1000, 2000)));
    assert_eq!(d.uptime_seconds, Some(93784.12));
    assert_eq!(
        d.partitions.as_deref(),
        Some(&[("/mnt/my disk".to_string(), 12), ("/".to_string(), 80)][..])
    );
    assert!(d.has_any_section());
}

#[test]
fn invalid_sections_are_none_and_non_linux_is_empty() {
    let d = parse_dump("MON_CPU=garbage\nMON_MEM=Memory: 1 kB\nMON_DF=none\nhello\n");
    assert!(d.cpu.is_none());
    assert!(d.mem.is_none());
    assert!(d.partitions.is_none());
    assert!(!d.has_any_section());
    assert!(!parse_dump("").has_any_section());
}

#[test]
fn cpu_and_net_deltas_match_csharp() {
    assert_eq!(cpu_delta(Some((80, 100)), Some((85, 120))), Some(75.0));
    assert_eq!(cpu_delta(Some((80, 100)), Some((80, 100))), None);
    assert_eq!(cpu_delta(None, Some((80, 100))), None);

    // 元组为 (rx, tx)：rx 对应下载、tx 对应上传（C# NetRate 同）。
    let (up, down) = net_rate(Some((0, 0)), Some((1_250_000, 2_500_000)), 2.0);
    assert_eq!(up, 10.0);
    assert_eq!(down, 5.0);
    assert_eq!(net_rate(None, Some((1, 2)), 2.0), (0.0, 0.0));
    assert_eq!(net_rate(Some((9, 9)), Some((1, 1)), 2.0), (0.0, 0.0));
}

#[test]
fn uptime_uses_largest_unit_with_singular() {
    assert_eq!(format_uptime(86_400.0), "1 day");
    assert_eq!(format_uptime(172_800.0), "2 days");
    assert_eq!(format_uptime(3_600.0), "1 hour");
    assert_eq!(format_uptime(7_200.0), "2 hours");
    assert_eq!(format_uptime(120.0), "2 min");
    assert_eq!(format_uptime(9.0), "9 s");
}

#[test]
fn format_omits_hidden_and_missing_segments() {
    let snap = MonitorSnapshot {
        host: Some("box".into()),
        cpu_percent: Some(42.4),
        ram: Some((1.5, 8.0)),
        net_up_mbps: Some(0.12),
        net_down_mbps: Some(1.5),
        uptime: Some(86_400.0),
        partitions: Some(vec![("/".into(), 80)]),
    };
    let all = MonitorOptions::default();
    assert_eq!(
        snap.format(all),
        "box  42%  1.50 GB / 8.00 GB  ↑0.12Mb/s ↓1.50Mb/s  1 day  /: 80%"
    );

    let no_cpu = MonitorOptions {
        show_cpu: false,
        ..all
    };
    assert!(!snap.format(no_cpu).contains("42%"));
}

use comtool_conn::remote_monitor::{MonitorEngine, MonitorEvent, SampleOutcome, spawn_monitor};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[test]
fn engine_first_sample_has_no_rate_then_uses_deltas() {
    let mut engine = MonitorEngine::new();
    let t0 = Instant::now();
    let first = engine.poll(&|| Ok(SAMPLE.to_string()), t0);
    let SampleOutcome::Snapshot(first) = first else {
        panic!("first")
    };
    assert!(first.cpu_percent.is_none());
    assert!(first.net_up_mbps.is_none());
    assert!(first.net_down_mbps.is_none());

    let second_raw = SAMPLE.replace("cpu  10 0 5 80 5", "cpu  20 0 5 80 5");
    let second = engine.poll(&|| Ok(second_raw.clone()), t0 + Duration::from_secs(2));
    let SampleOutcome::Snapshot(second) = second else {
        panic!("second")
    };
    assert_eq!(second.cpu_percent, Some(100.0), "dTotal=10、dIdle=0");
    assert_eq!(second.net_up_mbps, Some(0.0));
    assert_eq!(second.net_down_mbps, Some(0.0));
}

#[test]
fn two_consecutive_failures_stop_one_is_tolerated() {
    let mut engine = MonitorEngine::new();
    let t0 = Instant::now();
    assert_eq!(engine.poll(&|| Err("boom".into()), t0), SampleOutcome::Skip);
    assert_eq!(
        engine.poll(&|| Err("boom".into()), t0 + Duration::from_secs(2)),
        SampleOutcome::Failed("transport")
    );

    let mut engine = MonitorEngine::new();
    assert_eq!(engine.poll(&|| Ok(String::new()), t0), SampleOutcome::Skip);
    assert_eq!(
        engine.poll(&|| Ok("not linux".into()), t0 + Duration::from_secs(2)),
        SampleOutcome::Failed("unsupported")
    );
}

#[test]
fn success_resets_failure_counter() {
    let mut engine = MonitorEngine::new();
    let t0 = Instant::now();
    assert_eq!(engine.poll(&|| Err("x".into()), t0), SampleOutcome::Skip);
    assert!(matches!(
        engine.poll(&|| Ok(SAMPLE.to_string()), t0 + Duration::from_secs(1)),
        SampleOutcome::Snapshot(_)
    ));
    assert_eq!(
        engine.poll(&|| Err("x".into()), t0 + Duration::from_secs(2)),
        SampleOutcome::Skip
    );
}

#[test]
fn spawn_monitor_pushes_snapshot_and_stops() {
    let calls = AtomicUsize::new(0);
    let source: comtool_conn::remote_monitor::ExecSource = std::sync::Arc::new(move |_| {
        calls.fetch_add(1, Ordering::Relaxed);
        Ok(SAMPLE.to_string())
    });
    let mut handle = spawn_monitor(source, Duration::from_millis(10));
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got = false;
    while Instant::now() < deadline {
        if let Some(MonitorEvent::Snapshot(_)) = handle.try_recv() {
            got = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(got, "expected a snapshot event");
    handle.stop();
}

#[test]
fn stop_does_not_block_ui_thread_on_slow_source() {
    // 采集源（SSH exec）最长可等 5 s；stop 在 UI 线程上不得同步 join 它。
    let source: comtool_conn::remote_monitor::ExecSource = std::sync::Arc::new(|_| {
        std::thread::sleep(Duration::from_millis(400));
        Err("slow".into())
    });
    let mut handle = spawn_monitor(source, Duration::from_millis(10));
    std::thread::sleep(Duration::from_millis(20));
    let started = Instant::now();
    handle.stop();
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "stop 阻塞了 {:?}",
        started.elapsed()
    );
}
