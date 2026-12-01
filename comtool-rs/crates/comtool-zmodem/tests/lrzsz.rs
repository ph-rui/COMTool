//! 与真实 `lrzsz` 的双向互通测试。
//!
//! 需要 `sz` / `rz`（或 `lsz` / `lrz`）：优先取 `COMTOOL_LRZSZ_DIR`，
//! 其次 `PATH`。找不到时打印跳过信息，不算失败。

#![cfg(unix)]

mod support;

use std::time::{Duration, Instant};

use comtool_zmodem::{
    Detector, Direction, FRAME_ZRINIT, Receiver, Sender, Session, SessionEvent, temp_output_dir,
};

use support::{Peer, payload, skip_if_missing, temp_dir};

struct Null;

impl comtool_zmodem::Reporter for Null {}

fn receive_files(names: &[&str], tag: &str) {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir(&format!("{tag}-src"));
    let out = temp_dir(&format!("{tag}-out"));
    let mut expected = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let data = payload(64 * 1024, index as u32 + 1);
        std::fs::write(source.join(name), &data).unwrap();
        expected.push((name.to_string(), data));
    }

    let mut args: Vec<&str> = vec!["-b", "-q"];
    args.extend(names.iter().copied());
    let peer = Peer::start(true, &args, &source).expect("lrzsz available");
    let mut peer = peer;

    let mut receiver = Receiver::with_timeout(peer.io(), &out, Duration::from_secs(30));
    receiver.run(&mut Null).expect("receiver must succeed");
    peer.wait(Duration::from_secs(30));

    assert_eq!(receiver.files.len(), names.len());
    for (index, (name, data)) in expected.iter().enumerate() {
        let received = &receiver.files[index];
        assert_eq!(&received.name, name);
        assert_eq!(&received.size, &(data.len() as u64));
        assert_eq!(&std::fs::read(&received.path).unwrap(), data);
    }
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&out);
}

fn send_files(names: &[&str], tag: &str) {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir(&format!("{tag}-src"));
    let dest = temp_dir(&format!("{tag}-dest"));
    let mut sources = Vec::new();
    let mut expected = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let data = payload(48 * 1024, index as u32 + 11);
        let path = source.join(name);
        std::fs::write(&path, &data).unwrap();
        sources.push(path);
        expected.push((name.to_string(), data));
    }

    let mut peer = Peer::start(false, &["-y", "-b", "-q"], &dest).expect("lrzsz available");
    let mut sender = Sender::new(peer.io(), sources, None);
    sender.run(&mut Null).expect("sender must succeed");
    peer.wait(Duration::from_secs(30));

    for (name, data) in &expected {
        let path = dest.join(name);
        assert!(path.is_file(), "rz must create {name}");
        assert_eq!(&std::fs::read(&path).unwrap(), data);
    }
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn receive_256k_from_lsz() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("rx-256k-src");
    let out = temp_dir("rx-256k-out");
    let data = payload(256 * 1024, 7);
    std::fs::write(source.join("sample.bin"), &data).unwrap();

    let mut peer = Peer::start(true, &["-b", "-q", "sample.bin"], &source).expect("lrzsz");
    let mut receiver = Receiver::with_timeout(peer.io(), &out, Duration::from_secs(30));
    receiver.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(30));

    assert_eq!(receiver.files.len(), 1);
    assert_eq!(receiver.files[0].name, "sample.bin");
    assert_eq!(std::fs::read(&receiver.files[0].path).unwrap(), data);

    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn receive_1m_from_lsz() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("rx-1m-src");
    let out = temp_dir("rx-1m-out");
    let data = payload(1024 * 1024, 19);
    std::fs::write(source.join("big.bin"), &data).unwrap();

    let mut peer = Peer::start(true, &["-b", "-q", "big.bin"], &source).expect("lrzsz");
    let mut receiver = Receiver::with_timeout(peer.io(), &out, Duration::from_secs(60));
    receiver.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(30));

    assert_eq!(receiver.files.len(), 1);
    assert_eq!(std::fs::read(&receiver.files[0].path).unwrap(), data);

    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn receive_two_files_from_lsz() {
    receive_files(&["first file.txt", "second.bin"], "rx-two");
}

#[test]
fn receive_empty_from_lsz() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("rx-empty-src");
    let out = temp_dir("rx-empty-out");
    std::fs::write(source.join("empty.txt"), b"").unwrap();

    let mut peer = Peer::start(true, &["-b", "-q", "empty.txt"], &source).expect("lrzsz");
    let mut receiver = Receiver::with_timeout(peer.io(), &out, Duration::from_secs(30));
    receiver.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(30));

    assert_eq!(receiver.files.len(), 1);
    assert_eq!(receiver.files[0].size, 0);
    assert_eq!(std::fs::metadata(&receiver.files[0].path).unwrap().len(), 0);

    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn send_256k_to_lrz() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("tx-256k-src");
    let dest = temp_dir("tx-256k-dest");
    let data = payload(256 * 1024, 23);
    let path = source.join("up.bin");
    std::fs::write(&path, &data).unwrap();

    let mut peer = Peer::start(false, &["-y", "-b", "-q"], &dest).expect("lrzsz");
    let mut sender = Sender::new(peer.io(), vec![path], None);
    sender.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(30));

    assert_eq!(std::fs::read(dest.join("up.bin")).unwrap(), data);
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn send_1m_to_lrz() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("tx-1m-src");
    let dest = temp_dir("tx-1m-dest");
    let data = payload(1024 * 1024, 29);
    let path = source.join("up-big.bin");
    std::fs::write(&path, &data).unwrap();

    let mut peer = Peer::start(false, &["-y", "-b", "-q"], &dest).expect("lrzsz");
    let mut sender = Sender::new(peer.io(), vec![path], None);
    sender.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(60));

    assert_eq!(std::fs::read(dest.join("up-big.bin")).unwrap(), data);
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn send_two_files_to_lrz() {
    send_files(&["alpha.bin", "beta file.bin"], "tx-two");
}

#[test]
fn send_empty_to_lrz() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("tx-empty-src");
    let dest = temp_dir("tx-empty-dest");
    let path = source.join("zero.bin");
    std::fs::write(&path, b"").unwrap();

    let mut peer = Peer::start(false, &["-y", "-b", "-q"], &dest).expect("lrzsz");
    let mut sender = Sender::new(peer.io(), vec![path], None);
    sender.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(30));

    assert_eq!(std::fs::metadata(dest.join("zero.bin")).unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&dest);
}

/// 走与 UI 相同的接入路径：先检测 `ZRQINIT`，再把 remainder 交给接收会话。
#[test]
fn detector_then_receiver_end_to_end() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("detect-rx-src");
    let out = temp_output_dir();
    let data = payload(96 * 1024, 31);
    std::fs::write(source.join("detected.bin"), &data).unwrap();

    let mut peer = Peer::start(true, &["-b", "-q", "detected.bin"], &source).expect("lrzsz");
    let io = peer.io();
    let mut detector = Detector::new();
    let mut session: Option<Session> = None;
    let deadline = Instant::now() + Duration::from_secs(30);

    while Instant::now() < deadline {
        if let Some(active) = &mut session {
            if active.is_finished() {
                break;
            }
        }
        match io.read_some(8192, Some(Duration::from_millis(100))) {
            Ok(chunk) if !chunk.is_empty() => match &mut session {
                Some(active) => active.feed(&chunk),
                None => {
                    let result = detector.feed(&chunk);
                    if let Some(detection) = result.detection {
                        assert_eq!(detection.direction, Direction::Receive);
                        session = Some(Session::start_receive(out.clone(), detection.remainder));
                    }
                }
            },
            Ok(_) => {}
            Err(_) => {}
        }
        if let Some(active) = &mut session {
            for chunk in active.take_out() {
                io.write(&chunk).unwrap();
            }
        }
    }

    let mut session = session.expect("detector must see ZRQINIT");
    for chunk in session.take_out() {
        io.write(&chunk).unwrap();
    }
    peer.wait(Duration::from_secs(30));

    let completed = session
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            SessionEvent::Completed(result) => Some(result),
            SessionEvent::Failed(message) => panic!("transfer failed: {message}"),
            _ => None,
        })
        .expect("session must complete");
    assert_eq!(completed.files.len(), 1);
    assert_eq!(std::fs::read(&completed.files[0].path).unwrap(), data);

    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&out);
}

/// 先检测到 `ZRINIT`，再用检测头启动发送会话。
#[test]
fn send_after_detected_zrinit() {
    if skip_if_missing() {
        return;
    }
    let source = temp_dir("detect-tx-src");
    let dest = temp_dir("detect-tx-dest");
    let data = payload(80 * 1024, 37);
    let path = source.join("detected-up.bin");
    std::fs::write(&path, &data).unwrap();

    let mut peer = Peer::start(false, &["-y", "-b", "-q"], &dest).expect("lrzsz");
    let io = peer.io();
    let mut detector = Detector::new();
    let mut header = None;
    let mut remainder = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline && header.is_none() {
        if let Ok(chunk) = io.read_some(8192, Some(Duration::from_millis(100))) {
            let result = detector.feed(&chunk);
            if let Some(detection) = result.detection {
                assert_eq!(detection.direction, Direction::Send);
                header = Some(detection.header);
                remainder = detection.remainder;
            }
        }
    }
    let header = header.expect("detector must see ZRINIT");
    assert_eq!(header.frame_type, FRAME_ZRINIT);
    // 检测器已从流里取走头之后的部分，原样放回队列。
    io.feed(&remainder);

    let mut sender = Sender::new(io, vec![path], Some(header));
    sender.run(&mut Null).unwrap();
    peer.wait(Duration::from_secs(30));

    assert_eq!(std::fs::read(dest.join("detected-up.bin")).unwrap(), data);
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&dest);
}

/// 检测器在真实 lrzsz 流量上不能误伤普通文本。
#[test]
fn detector_does_not_consume_plain_text() {
    let mut detector = Detector::new();
    let result = detector.feed(b"login: root\r\n$ ls -la\r\n");
    assert!(result.detection.is_none());
    assert_eq!(result.terminal, b"login: root\r\n$ ls -la\r\n");
}
