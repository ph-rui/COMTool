//! ZMODEM 测试对端：TCP 监听，配合 app 做端到端回环验收。
//!
//! ```text
//! cargo run --release -p comtool-zmodem --example peer -- \
//!   --listen 127.0.0.1:2401 --mode send --file D:\in\src.bin [--delay-ms 30]
//!   --connect 127.0.0.1:2401 --mode receive --out D:\peer-out
//! cargo run --release -p comtool-zmodem --example peer -- \
//!   --listen 127.0.0.1:2402 --mode receive --out D:\peer-out
//! ```
//!
//! 只接受一个 TCP 连接。读线程把 socket 字节喂给 `Io`，写线程排空 `out_rx`；
//! 传输结束关闭 socket，进程以 0 退出表示成功。

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use comtool_zmodem::{Io, Receiver, Reporter, Sender};

struct Args {
    listen: Option<String>,
    connect: Option<String>,
    mode: String,
    files: Vec<PathBuf>,
    out: PathBuf,
    delay: Duration,
}

fn parse_args() -> Result<Args, String> {
    let mut listen = None;
    let mut connect = None;
    let mut mode = None;
    let mut files = Vec::new();
    let mut out = None;
    let mut delay_ms = 0u64;

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--listen" => listen = args.next(),
            "--connect" => connect = args.next(),
            "--mode" => mode = args.next(),
            "--file" => files.push(PathBuf::from(args.next().ok_or("--file requires a path")?)),
            "--out" => out = args.next().map(PathBuf::from),
            "--delay-ms" => {
                let value = args.next().ok_or("--delay-ms requires a number")?;
                delay_ms = value
                    .parse()
                    .map_err(|_| format!("invalid --delay-ms: {value}"))?;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let mode = mode.ok_or("--mode send|receive is required")?;
    if mode != "send" && mode != "receive" {
        return Err(format!("invalid --mode: {mode}"));
    }
    if mode == "send" && files.is_empty() {
        return Err("--mode send requires at least one --file".into());
    }
    let out = out.unwrap_or_else(|| std::env::temp_dir().join("comtool-peer-out"));

    if listen.is_some() == connect.is_some() {
        return Err("exactly one of --listen or --connect is required".into());
    }

    Ok(Args {
        listen,
        connect,
        mode,
        files,
        out,
        delay: Duration::from_millis(delay_ms),
    })
}

struct DelayReporter {
    delay: Duration,
}

impl Reporter for DelayReporter {
    fn file_start(&mut self, name: &str, size: Option<u64>, is_send: bool) {
        eprintln!(
            "peer: {} {name} ({})",
            if is_send { "sending" } else { "receiving" },
            size.map_or_else(|| "unknown".to_string(), |value| format!("{value} bytes"))
        );
    }

    fn progress(&mut self, _name: &str, _sent: u64, _total: Option<u64>, _is_send: bool) {
        if !self.delay.is_zero() {
            thread::sleep(self.delay);
        }
    }

    fn file_complete(&mut self, name: &str, _is_send: bool) {
        eprintln!("peer: finished {name}");
    }
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::Interrupted
    )
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("peer: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let stream = if let Some(address) = &args.connect {
        eprintln!("peer: connecting to {address}");
        std::net::TcpStream::connect(address)
            .map_err(|error| format!("connect {address}: {error}"))?
    } else {
        let address = args.listen.as_deref().unwrap_or_default();
        let listener =
            TcpListener::bind(address).map_err(|error| format!("bind {address}: {error}"))?;
        eprintln!("peer: listening on {address}");
        let (stream, peer) = listener
            .accept()
            .map_err(|error| format!("accept: {error}"))?;
        eprintln!("peer: connection from {peer}");
        stream
    };
    let _ = stream.set_nodelay(true);

    let read_stream = stream
        .try_clone()
        .map_err(|error| format!("clone stream: {error}"))?;
    let write_stream = stream
        .try_clone()
        .map_err(|error| format!("clone stream: {error}"))?;
    let shutdown = stream;

    let (io, out_rx) = Io::new();

    // Windows 上 shutdown(Read) 不会唤醒阻塞中的 recv，改用读超时 +
    // 退出标志，让 reader 在协议结束后 300 ms 内自行退出。
    let done = Arc::new(AtomicBool::new(false));
    let reader_done = done.clone();
    let reader_io = io.clone();
    let reader = thread::spawn(move || {
        let mut stream = read_stream;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
        let mut buffer = [0u8; 8192];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => reader_io.feed(&buffer[..read]),
                Err(error) if is_timeout(&error) => {
                    if reader_done.load(Ordering::SeqCst) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let writer = thread::spawn(move || {
        let mut stream = write_stream;
        for chunk in out_rx {
            if stream.write_all(&chunk).is_err() {
                break;
            }
            let _ = stream.flush();
        }
    });

    let outcome = {
        let mut reporter = DelayReporter { delay: args.delay };
        if args.mode == "send" {
            let mut sender = Sender::new(io.clone(), args.files.clone(), None);
            sender.run(&mut reporter)
        } else {
            let mut receiver = Receiver::new(io.clone(), &args.out);
            receiver.run(&mut reporter)
        }
    };

    // 先让读线程退出：它持有 Io 的发送端克隆，读端不结束则写线程的
    // out_rx 永远等不到通道关闭；写线程随后把队列里剩余的字节（ZFIN/OO）刷完。
    done.store(true, Ordering::SeqCst);
    drop(io);
    let _ = reader.join();
    let _ = writer.join();
    let _ = shutdown.shutdown(Shutdown::Both);

    outcome.map_err(|error| error.to_string())
}
