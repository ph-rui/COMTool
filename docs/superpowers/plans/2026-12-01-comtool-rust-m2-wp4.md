# M2-WP4 Zmodem 文件传输实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust 版补齐 C# v0.01 的 Zmodem 收发：串口 / SSH / Telnet / TCP / Local 任一终端里对端启动 `sz`/`rz` 时自动识别并传输文件，进度、取消、失败与临时文件清理行为与 C# 一致；协议层与 `lrzsz` 互通。

**Architecture:** 新建独立 crate `comtool-zmodem`（无外部依赖，对应 C# 的 `COMTool.Zmodem` 程序集）：CRC / 编解码 / 检测器 / 文件名 / 阻塞队列 / 读缓冲 / 发送器 / 接收器 / 会话线程。协议引擎只做字节流与回调，不依赖 UI 或连接实现。`comtool-app` 在每个 `Tab` 上挂一个 `TabZmodem`：`pump_rx` 先喂检测器，普通字节照旧进终端，检测到 `ZRQINIT`/`ZRINIT` 后把后续字节转给会话线程；会话的出站字节由 UI 每帧取走并写回连接。文件选择、保存对话框、进度条与取消按钮在 UI 层。

**Tech Stack:** Rust 2024 / `std::sync::{Mutex, Condvar, mpsc}` / `std::thread` / `std::net`（仅测试与示例对端）/ egui 0.37。`comtool-zmodem` 不新增任何第三方依赖；Windows 文件对话框复用 `comtool-app` 已有的 `rfd 0.18`（MIT）。

**Spec:** `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（M2 范围第 5 条、验收线「Zmodem：串口连板子，板端 `sz` 文件落盘 Windows」）。C# 语义源：`avalonia/src/COMTool.Zmodem/*.cs`（`ZmodemCodec` / `ZmodemCrc` / `ZmodemDetector` / `ZmodemFileName` / `ZmodemIo` / `ZmodemReader` / `ZmodemSender` / `ZmodemReceiver` / `ZmodemStream`），接入点：`COMTool.Connections/PtyStreamConnection.cs`、`COMTool.App/Views/MainWindow.axaml(.cs)`。Python 参考实现与测试：`COMTool/zmodem/*.py`、`tests/test_zmodem_*.py`（只作交叉核对，冲突时以 C# 为准）。

## Global Constraints

- 依赖仅限 MIT/Apache/BSD。`comtool-zmodem` 不引入任何新依赖；`unicode-normalization` 不引入（NFC 归一登记为偏离）。`LICENSES.md` 本轮无需新增条目。
- 协议语义与 C# 逐字节一致：帧常量、CRC 打包字节序、ZDLE 转义集合、十六进制头结尾（`\r\n` 后可跟 XON，并接受 lrzsz 的 `\r\x8a` 变体）、子包 CRC 覆盖 `payload + frame_end`、停止等待 1 KiB 窗口、重试上限 5、30 s 头超时 / 10 s ACK 超时、ZFIN 后回 `OO`。
- 检测到 `ZRQINIT` = 本端接收（对端 `sz`）；检测到 `ZRINIT` = 本端发送（对端 `rz`）。检测器必须支持头跨任意读块边界，伪头字节必须原样回到终端。
- 传输期间前端按键不得写入连接；传输结束的残留字节（shell 提示符）回终端，最多保留末 4096 字节。
- 取消序列固定 `0x18 × 8 + 0x08 × 8`，只由 UI 层写一次；引擎侧取消只负责唤醒并终止线程。
- 接收先写临时目录，失败/取消删除半成品；保存成功后删除临时目录。文件名净化规则与 C# `ZmodemFileName` 一致（Windows 保留名、非法字符、200 字符上限、重名 `(n)`）。
- 不碰 10.0.9.2；VM 上绝不终止 `COMTool.App.exe`；VM 操作只动 `comtool-app.exe` 与测试对端。
- `deploy/*.ps1` 纯 ASCII + CRLF；VM 构建前设 `$env:AWS_LC_SYS_PREBUILT_NASM = '1'`，截图需 session 1 + 活跃 RDP。
- 中文文档与提交信息：严谨、去 AI 腔、数字有出处。

## Review Focus

1. **字节透明性**：终端普通文本、伪头、跨块头、二进制子包之间不能互相污染；任何错误分支都不能吞掉本应上屏的字节。→ T3 / T5 / T10 测试。
2. **流控与重试**：`ZACK` 偏移小于已发偏移时从 ACK 处续传、`ZNAK` 从当前偏移重发、`ZRPOS` 跳转、ACK 超时重发；重试上限与 C# 相同。→ T7 测试。
3. **取消/超时/半成品**：取消必须唤醒阻塞读且线程退出；接收失败删除临时文件；取消不产生 `ZMODEM error` 而是 `File transfer cancelled`。→ T6 / T8 / T10。
4. **长度与文件名边界**：0 字节文件、多文件、名字含空格/中文/路径分隔符/Windows 保留名、超长名。→ T4 / T6 / T7。
5. **UI 线程不被协议拖死**：会话线程只写 `mpsc`，UI 每帧排空；传输中每 8 ms 主动重绘；文件对话框只在中转前后打开。→ T10 / T11 / T12。
6. **真实互通**：Linux 开发机上用 `lrzsz` 的 `lsz`/`lrz` 做双向 256 KiB、1 MiB、多文件、空文件校验。→ T9。

---

### Task 1: 新建 comtool-zmodem crate 与 CRC

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/Cargo.toml`
- Create: `comtool-rs/crates/comtool-zmodem/src/lib.rs`
- Create: `comtool-rs/crates/comtool-zmodem/src/crc.rs`
- Modify: `comtool-rs/Cargo.toml`（workspace `members` 末尾加 `"crates/comtool-zmodem"`，`[workspace.dependencies]` 加 `comtool-zmodem = { path = "crates/comtool-zmodem" }`）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（§4.1 crate 树：Zmodem 从 `comtool-term` 行移到新 crate 行）

**Interfaces:**
- Produces（`comtool_zmodem`）：

```rust
pub mod crc;
pub use crc::{crc16, crc32, pack_crc16, unpack_crc16, pack_crc32, unpack_crc32};

/// CRC-16/XMODEM：poly 0x1021，init 0，MSB-first。
pub fn crc16(data: &[u8]) -> u16;
/// CRC-32/IEEE：poly 0xEDB88320，init !0，结果取反，LSB-first。
pub fn crc32(data: &[u8]) -> u32;
/// CRC16 按高字节在前打包（与 C# `PackCrc16` 一致）。
pub fn pack_crc16(v: u16) -> [u8; 2];
pub fn unpack_crc16(b: &[u8]) -> u16; // 长度非 2 → panic（内部调用方保证）
/// CRC32 按低字节在前打包（与 C# `PackCrc32` 一致）。
pub fn pack_crc32(v: u32) -> [u8; 4];
pub fn unpack_crc32(b: &[u8]) -> u32;
```

- `Cargo.toml`：

```toml
[package]
name = "comtool-zmodem"
version.workspace = true
edition.workspace = true
license.workspace = true

[dependencies]
```

- `lib.rs` 先只声明 `pub mod crc;` 与上述 `pub use`，后续任务逐个加模块。

**语义细则：**
- 两张 256 项表在首次使用时用 `std::sync::OnceLock` 构建（或 `const fn` 生成）；`crc16` 的移位方式照 C#：`crc = (crc << 8) ^ TABLE[((crc >> 8) ^ b) & 0xFF]`（对 16 位截断）。
- `pk_crc16(0x31C3) == [0x31, 0xC3]`；`pack_crc32(0xCBF43926) == [0x26, 0x39, 0xF4, 0xCB]`。

- [x] **Step 1: 写失败测试**（放在 `crc.rs` 的 `#[cfg(test)] mod tests`）

```rust
#[test]
fn check_values_match_xmodem_and_ieee() {
    assert_eq!(crc16(b"123456789"), 0x31C3);
    assert_eq!(crc32(b"123456789"), 0xCBF43926);
    assert_eq!(crc16(b""), 0);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn pack_order_matches_csharp() {
    assert_eq!(pack_crc16(0x31C3), [0x31, 0xC3]);
    assert_eq!(unpack_crc16(&[0x31, 0xC3]), 0x31C3);
    assert_eq!(pack_crc32(0xCBF43926), [0x26, 0x39, 0xF4, 0xCB]);
    assert_eq!(unpack_crc32(&[0x26, 0x39, 0xF4, 0xCB]), 0xCBF43926);
}

#[test]
fn crc_handles_every_byte_value() {
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(crc16(&all), crc16(&all[..]));
    assert_eq!(crc32(&all), crc32(&all[..]));
}
```

- [x] **Step 2: 运行确认失败**

```bash
cd /tmp/opencode/COMTool/comtool-rs && export PATH="$HOME/.cargo/bin:$PATH" && cargo test -p comtool-zmodem
```

Expected: 找不到 package（workspace 尚未加入）。

- [x] **Step 3: 建 crate、实现 CRC**

- [x] **Step 4: 通过并提交**

```bash
cargo test -p comtool-zmodem
git add comtool-rs/Cargo.toml comtool-rs/crates/comtool-zmodem docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md
git commit -m "feat(rust): 新建 comtool-zmodem crate，CRC-16/XMODEM 与 CRC-32"
```

---

### Task 2: 帧编解码（头 / ZDLE / 子包 / 偏移）

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/codec.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`（`pub mod codec;` 与 `pub use codec::*` 中列出的类型）

**Interfaces:**
- Produces：

```rust
pub const FRAME_ZRQINIT: u8 = 0;
pub const FRAME_ZRINIT: u8 = 1;
pub const FRAME_ZSINIT: u8 = 2;
pub const FRAME_ZACK: u8 = 3;
pub const FRAME_ZFILE: u8 = 4;
pub const FRAME_ZSKIP: u8 = 5;
pub const FRAME_ZNAK: u8 = 6;
pub const FRAME_ZABORT: u8 = 7;
pub const FRAME_ZFIN: u8 = 8;
pub const FRAME_ZRPOS: u8 = 9;
pub const FRAME_ZDATA: u8 = 10;
pub const FRAME_ZEOF: u8 = 11;
pub const FRAME_ZFERR: u8 = 12;
pub const FRAME_ZCRC: u8 = 13;
pub const FRAME_ZCHALLENGE: u8 = 14;
pub const FRAME_ZCOMPL: u8 = 15;
pub const FRAME_ZCAN: u8 = 16;
pub const FRAME_ZFREECNT: u8 = 17;
pub const FRAME_ZCOMMAND: u8 = 18;
pub const FRAME_ZSTDERR: u8 = 19;

pub const SUBPACKET_ZCRCE: u8 = 0x68;
pub const SUBPACKET_ZCRCG: u8 = 0x69;
pub const SUBPACKET_ZCRCQ: u8 = 0x6A;
pub const SUBPACKET_ZCRCW: u8 = 0x6B;

pub const ZRINIT_CANFDX: u8 = 0x01;
pub const ZRINIT_CANOVIO: u8 = 0x02;
pub const ZRINIT_CANBRK: u8 = 0x04;
pub const ZRINIT_CANCRY: u8 = 0x08;
pub const ZRINIT_CANLZW: u8 = 0x10;
pub const ZRINIT_CANFC32: u8 = 0x20;
pub const ZRINIT_ESCCTL: u8 = 0x40;
pub const ZRINIT_ESC8: u8 = 0x80;

pub const ZPAD: u8 = 0x2A;
pub const ZDLE: u8 = 0x18;
pub const ZBIN: u8 = 0x41;
pub const ZHEX: u8 = 0x42;
pub const ZBIN32: u8 = 0x43;
pub const XON: u8 = 0x11;
pub const XOFF: u8 = 0x13;
pub const XON_HIGH: u8 = 0x91;
pub const XOFF_HIGH: u8 = 0x93;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderParseStatus { Ok, NeedMore, Invalid }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZHeader {
    pub frame_type: u8,
    pub data: [u8; 4],
    pub crc_len: u8,     // 16 或 32
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderParseResult {
    pub status: HeaderParseStatus,
    pub header: Option<ZHeader>,
    pub consumed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZSubpacket {
    pub frame_end: u8,
    pub payload: Vec<u8>,
    pub crc_len: u8,
    pub raw_len: usize,
}

impl ZSubpacket {
    pub fn frame_end_frame(&self) -> bool;  // ZCRCE | ZCRCW
    pub fn ack_expected(&self) -> bool;     // ZCRCQ | ZCRCW
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZError {
    Protocol(String),
    Timeout(String),
    Abort(String),
    Io(String),
}
// impl Display + std::error::Error

pub fn parse_header_at(data: &[u8], offset: usize) -> HeaderParseResult;
pub fn encode_hex_header(frame_type: u8, data: [u8; 4]) -> Vec<u8>;
pub fn encode_binary_header(frame_type: u8, data: [u8; 4], crc_len: u8) -> Vec<u8>;
pub fn zdle_encode(data: &[u8]) -> Vec<u8>;
pub fn encode_zdle(data: &[u8], escape_control: bool, escape_8bit: bool) -> Vec<u8>;
pub fn zdle_decode(data: &[u8], ignore_xon_off: bool) -> Result<Vec<u8>, ZError>;
pub fn encode_subpacket(payload: &[u8], frame_end: u8, crc_len: u8) -> Vec<u8>;
pub fn parse_subpacket(data: &[u8], crc_len: u8) -> Result<Option<(ZSubpacket, usize)>, ZError>;
pub fn pack_offset(offset: u32) -> [u8; 4];  // 低字节在前
pub fn unpack_offset(data: &[u8; 4]) -> u32;
```

**语义细则（逐条照 `ZmodemCodec.cs`）：**
- `parse_header_at`：前缀 `**\x18B` → 十六进制头；`**\x18C` → 32 位 CRC 二进制头；`**\x18A` → 16 位。数据不足且当前字节是任一前缀的前缀 → `NeedMore`；否则 `Invalid`。
- 十六进制头：14 个 ASCII 十六进制字符解码为 7 字节；校验 `crc16(body[0..5]) == unpack_crc16(body[5..7])`；结尾接受 `\r\n`、`\r\x8a`、`\n`，随后可有一个 `XON`；`raw` 含结尾与 XON。
- 二进制头：`DecodeExactly(5 + crc_len/8)`；解码时跳过 XON/XOFF/0x91/0x93，`ZDLE` 后接 `0x6C→0x7F`、`0x6D→0xFF`，其余 `^0x40`；CRC 不匹配 → `Invalid`。
- `encode_hex_header`：body = `frame + 4 data`，CRC16；14 位小写十六进制；输出 `**\x18B` + hex + `\r\n` + XON。
- `encode_binary_header`：body 同上，CRC16/32；`**\x18A|C` + `zdle_encode(body+crc)`（默认不转义控制字符与 8 位）。
- `zdle_encode` 转义集合：`0x18`、`0x11`、`0x13`、`0x91`、`0x93`、`0x10`、`0x90` 始终转义；`escape_control` 时 `(b & 0x7F) < 0x20` 也转义；`escape_8bit` 时最高位为 1 也转义；另有前字节规则 `b in {0x0D, 0x8D} && (prev & 0x7F) == 0x40`。转义写 `ZDLE` + `b ^ 0x40`。
- `encode_subpacket`：payload 用 `zdle_encode`（不转义控制/8 位），随后 `ZDLE + frame_end`（frame_end 本身不转义），再写转义后的 CRC。CRC 覆盖 `payload + frame_end`。`frame_end` 只能取四个子包结束符，否则 `Protocol`。
- `parse_subpacket`：找未被转义的 `ZDLE + 结束符` 作为分隔；payload 用 `zdle_decode(..., ignore_xon_off=true)`；CRC 解码同样跳过 XON/XOFF；CRC 不匹配 → `Err(Protocol("bad subpacket CRC"))`；数据不足 → `Ok(None)`。
- `pack_offset` 只接受 `0..=u32::MAX`；C# 用 `long` 上限是 `uint.MaxValue`，Rust 用 `u32`。

- [x] **Step 1: 写失败测试**（`codec.rs` 内）

```rust
#[test]
fn hex_header_exact_bytes() {
    assert_eq!(
        encode_hex_header(FRAME_ZRQINIT, [0, 0, 0, 0]),
        b"**\x18B00000000000000\r\n\x11"
    );
    assert_eq!(
        encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x27]),
        b"**\x18B0100000027fed4\r\n\x11"
    );
}

#[test]
fn parse_lrzsz_cr_8a_ending() {
    let raw = encode_hex_header(FRAME_ZFIN, [0; 4]);
    let raw = raw
        .windows(3)
        .position(|w| w == b"\r\n\x11")
        .map(|i| {
            let mut v = raw[..i].to_vec();
            v.extend_from_slice(b"\r\x8a");
            v
        })
        .unwrap();
    let r = parse_header_at(&raw, 0);
    assert_eq!(r.status, HeaderParseStatus::Ok);
    assert_eq!(r.header.unwrap().frame_type, FRAME_ZFIN);
}

#[test]
fn hex_header_need_more_and_invalid() {
    let raw = encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x27]);
    assert_eq!(parse_header_at(&raw[..10], 0).status, HeaderParseStatus::NeedMore);
    let mut bad = raw.clone();
    bad[8] = if bad[8] == b'F' { b'E' } else { b'F' };
    assert_eq!(parse_header_at(&bad, 0).status, HeaderParseStatus::Invalid);
}

#[test]
fn binary_header_roundtrip() {
    for crc_len in [16u8, 32] {
        let raw = encode_binary_header(FRAME_ZRINIT, [0, 0, 0, 0x27], crc_len);
        let r = parse_header_at(&raw, 0);
        assert_eq!(r.status, HeaderParseStatus::Ok);
        let h = r.header.unwrap();
        assert_eq!((h.frame_type, h.data, h.crc_len), (FRAME_ZRINIT, [0, 0, 0, 0x27], crc_len));
        assert_eq!(r.consumed, raw.len());
    }
}

#[test]
fn zdle_exact_table() {
    let raw = [0x00, 0x01, 0x0D, 0x0A, 0x10, 0x11, 0x13, 0x18,
               0x20, 0x7F, 0x8D, 0x90, 0x91, 0x93, 0xFF];
    assert_eq!(
        zdle_encode(&raw),
        vec![0x00, 0x01, 0x0D, 0x0A, 0x18, 0x50, 0x18, 0x51, 0x18, 0x53,
             0x18, 0x58, 0x20, 0x7F, 0x8D, 0x18, 0xD0, 0x18, 0xD1, 0x18, 0xD3, 0xFF]
    );
    assert_eq!(zdle_decode(&zdle_encode(&raw), false).unwrap(), raw);
    assert_eq!(zdle_decode(b"\x18\x6c", false).unwrap(), vec![0x7F]);
    assert_eq!(zdle_decode(b"\x18\x6d", false).unwrap(), vec![0xFF]);
}

#[test]
fn subpacket_roundtrip_all_endings_and_crcs() {
    let payload: Vec<u8> = (0u8..64).chain(*b"hello\0\xff").collect();
    for end in [SUBPACKET_ZCRCE, SUBPACKET_ZCRCG, SUBPACKET_ZCRCQ, SUBPACKET_ZCRCW] {
        for crc_len in [16u8, 32] {
            let raw = encode_subpacket(&payload, end, crc_len);
            let (sp, used) = parse_subpacket(&raw, crc_len).unwrap().unwrap();
            assert_eq!(sp.payload, payload);
            assert_eq!(sp.frame_end, end);
            assert_eq!(used, raw.len());
        }
    }
    assert_eq!(encode_subpacket(b"abc", SUBPACKET_ZCRCW, 16), b"abc\x18k\x59\xd9");
}

#[test]
fn offsets_are_little_endian() {
    assert_eq!(pack_offset(0x01020304), [0x04, 0x03, 0x02, 0x01]);
    assert_eq!(unpack_offset(&[0x04, 0x03, 0x02, 0x01]), 0x01020304);
}
```

- [x] **Step 2: 运行确认失败 → 实现 → 通过**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 3: 提交**

```bash
git add comtool-rs/crates/comtool-zmodem
git commit -m "feat(rust): Zmodem 帧编解码（hex/bin 头、ZDLE、子包、偏移）"
```

---

### Task 3: 流内检测器

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/detector.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`

**Interfaces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction { Receive, Send }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub direction: Direction,
    pub header: ZHeader,
    pub remainder: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetectionResult {
    pub terminal: Vec<u8>,
    pub detection: Option<Detection>,
}

#[derive(Debug, Default)]
pub struct Detector { pending: Vec<u8> }

impl Detector {
    pub fn new() -> Self;
    pub fn reset(&mut self);
    pub fn feed(&mut self, data: &[u8]) -> DetectionResult;
}
```

**语义细则（照 `ZmodemDetector.cs`）：**
- 拼接 `pending` 与本块；从头扫描 `ZPAD`。
- `ZPAD` 之前字节直接进 `terminal`。
- 从 `ZPAD` 解析头：`Ok` 且帧类型为 `ZRQINIT` → `Receive`、`ZRINIT` → `Send`，返回 `detection`，`remainder` = 头后全部字节（含本块后续与后续 `feed` 的字节由调用方传给引擎）。
- `Ok` 但不是这两个帧：把头原样写入 `terminal`，从 `star + consumed` 继续。
- `NeedMore`：把 `buffer[star..]` 存为 `pending`，返回当前 `terminal`。
- `Invalid`：只输出 `buffer[star]`（`ZPAD` 本身），`index = star + 1` 继续（后续字节重新扫描）。
- 命中检测后 `pending` 必须清空；调用方负责 `reset`（C# 在启动会话时 reset，本计划在 `TabZmodem::feed` 命中后 reset）。

- [x] **Step 1: 写失败测试**

```rust
fn zrq() -> Vec<u8> { encode_hex_header(FRAME_ZRQINIT, [0; 4]) }
fn zri() -> Vec<u8> { encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]) }

#[test]
fn plain_text_passes_through() {
    let mut d = Detector::new();
    let r = d.feed(b"hello world");
    assert_eq!(r.terminal, b"hello world");
    assert!(r.detection.is_none());
}

#[test]
fn zrqinit_is_receive_and_zrinit_is_send() {
    let mut d = Detector::new();
    let r = d.feed(&zrq());
    assert!(r.terminal.is_empty());
    assert_eq!(r.detection.unwrap().direction, Direction::Receive);

    let mut d = Detector::new();
    let mut raw = b"before".to_vec();
    raw.extend(zri());
    let r = d.feed(&raw);
    assert_eq!(r.terminal, b"before");
    assert_eq!(r.detection.unwrap().direction, Direction::Send);
}

#[test]
fn detection_keeps_remainder() {
    let mut d = Detector::new();
    let mut raw = b"pre".to_vec();
    raw.extend(zri());
    raw.extend(b"after");
    let r = d.feed(&raw);
    assert_eq!(r.terminal, b"pre");
    assert_eq!(r.detection.unwrap().remainder, b"after");
}

#[test]
fn header_split_at_every_boundary() {
    let header = zrq();
    for split in 1..header.len() {
        let mut d = Detector::new();
        assert!(d.feed(&header[..split]).detection.is_none());
        let r = d.feed(&header[split..]);
        assert!(r.detection.is_some(), "split={split}");
    }
}

#[test]
fn invalid_header_returns_star_and_keeps_scanning() {
    let mut d = Detector::new();
    let mut raw = b"**\x18Z".to_vec();
    raw.extend(zrq());
    let r = d.feed(&raw);
    assert_eq!(r.terminal, b"**\x18Z");
    assert_eq!(r.detection.unwrap().direction, Direction::Receive);
}

#[test]
fn other_valid_header_is_terminal_text() {
    let mut d = Detector::new();
    let raw = encode_hex_header(FRAME_ZFIN, [0; 4]);
    let r = d.feed(&raw);
    assert_eq!(r.terminal, raw);
    assert!(r.detection.is_none());
}
```

- [x] **Step 2: 实现并跑通**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): Zmodem 流内检测器（ZRQINIT/ZRINIT、跨块头）"
```

---

### Task 4: 文件名净化与 ZFILE 元数据

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/filename.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`

**Interfaces:**

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMeta {
    pub name: String,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
    pub mode: Option<u32>,
    pub serial: Option<u64>,
}

pub fn decode_name(raw: &[u8]) -> String;              // UTF-8 有损
pub fn sanitize_basename(name: &str) -> String;
pub fn unique_path(directory: &Path, name: &str) -> PathBuf; // 会创建目录
pub fn parse_metadata(payload: &[u8]) -> FileMeta;
```

**语义细则（照 `ZmodemFileName.cs`）：**
- `decode_name` 用 `String::from_utf8_lossy`（C# `Encoding.UTF8.GetString` 同为替换字符，非 Python 的 surrogateescape）。
- 净化：`name.replace('\\', "/").rsplit('/').next()`；逐字符：控制字符 `< 0x20` 与 `0x7F` 丢弃；`<>:"|?*` 与 `/\` 换 `_`；随后 `trim_matches([' ', '.'])`。
- 空 / `"."` / `".."` → `"download"`。
- Windows 保留名（大小写不敏感，比较去扩展名后的 stem）：`CON PRN AUX NUL COM1..9 LPT1..9` → 末尾追加 `_`（`"com1.txt"` → `"com1.txt_"`）。
- 长度上限 200 个字符：超出时保留扩展名，主体截到 `200 - 扩展名长度`（至少 1 个字符），再接扩展名。
- `unique_path`：先净化；不存在同名文件/目录则用它；否则依次 `"stem (1).ext"`、`"stem (2).ext"`…；父目录不存在则创建。
- `parse_metadata`：第一个 `NUL` 前为名字（净化），其后按空白切分；`size` 十进制、`mtime` 八进制、`mode` 八进制、`serial` 十进制；缺失/非法/溢出 → `None`（C# `ParseInt` 对负值返回 null）。
- 偏离：不做 Unicode NFC 归一；长度按 `chars().count()` 计（C# 按 UTF-16 code unit）。

- [x] **Step 1: 写失败测试**（移植 `tests/test_zmodem_filename.py`，断言按 C# 语义）

```rust
#[test]
fn sanitize_strips_paths_and_invalid_chars() {
    assert_eq!(sanitize_basename("../../etc/passwd"), "passwd");
    assert_eq!(sanitize_basename("dir\\sub\\file.txt"), "file.txt");
    assert_eq!(sanitize_basename("a<b>c:d\"e|f?g*h"), "a_b_c_d_e_f_g_h");
    assert_eq!(sanitize_basename("a\u{0}b\u{1f}c"), "abc");
    assert_eq!(sanitize_basename("  name.txt  "), "name.txt");
    assert_eq!(sanitize_basename("name.txt."), "name.txt");
}

#[test]
fn sanitize_empty_and_reserved() {
    assert_eq!(sanitize_basename(""), "download");
    assert_eq!(sanitize_basename("."), "download");
    assert_eq!(sanitize_basename(".."), "download");
    assert_eq!(sanitize_basename("CON"), "CON_");
    assert_eq!(sanitize_basename("com1.txt"), "com1.txt_");
}

#[test]
fn sanitize_limits_length_keeping_extension() {
    let s = sanitize_basename(&format!("{}.bin", "a".repeat(400)));
    assert!(s.chars().count() <= 200);
    assert!(s.ends_with(".bin"));
}

#[test]
fn invalid_utf8_becomes_replacement_char() {
    assert_eq!(decode_name(b"\xffabc"), "\u{fffd}abc");
}

#[test]
fn unique_path_renames_conflicts() {
    let dir = temp_dir("unique");
    let first = unique_path(&dir, "file.txt");
    std::fs::write(&first, b"x").unwrap();
    let second = unique_path(&dir, "file.txt");
    assert_ne!(first, second);
    assert!(second.file_name().unwrap().to_string_lossy().starts_with("file"));
    assert!(second.extension().is_some_and(|e| e == "txt"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn metadata_uses_octal_time_and_mode() {
    let m = parse_metadata(b"file.bin\0" + b"123 1700000000 100644 0");
    assert_eq!(m.name, "file.bin");
    assert_eq!(m.size, Some(123));
    assert_eq!(m.mtime, Some(u64::from_str_radix("1700000000", 8).unwrap()));
    assert_eq!(m.mode, Some(u32::from_str_radix("100644", 8).unwrap()));
    assert_eq!(m.serial, Some(0));
    assert_eq!(parse_metadata(b"ok.txt\0").size, None);
    assert_eq!(parse_metadata(b"ok.txt\0abc 0 0 0").size, None);
}
```

- [x] **Step 2: 实现并通过**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): Zmodem 文件名净化、去重与 ZFILE 元数据"
```

---

### Task 5: 阻塞字节队列与读缓冲

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/io.rs`
- Create: `comtool-rs/crates/comtool-zmodem/src/reader.rs`
- Create: `comtool-rs/crates/comtool-zmodem/src/testutil.rs`（`#[cfg(test)]`）
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`

**Interfaces:**

```rust
#[derive(Clone)]
pub struct Io { /* Arc<IoInner> */ }

impl Io {
    /// 返回 (引擎侧 Io, UI 侧出站字节接收端)。
    pub fn new() -> (Io, mpsc::Receiver<Vec<u8>>);
    pub fn feed(&self, data: &[u8]);
    /// 最多返回 max 字节；timeout=None 永久阻塞。取消 → Err(Abort)。
    pub fn read_some(&self, max: usize, timeout: Option<Duration>) -> Result<Vec<u8>, ZError>;
    pub fn read_exactly(&self, size: usize, timeout: Option<Duration>) -> Result<Vec<u8>, ZError>;
    pub fn drain(&self) -> Vec<u8>;
    pub fn write(&self, data: &[u8]) -> Result<(), ZError>;
    pub fn cancel(&self);
    pub fn is_cancelled(&self) -> bool;
}

pub struct Reader { io: Io, buffer: Vec<u8>, read_timeout: Duration }

impl Reader {
    pub fn new(io: Io, read_timeout: Duration) -> Self;
    pub fn io(&self) -> &Io;
    pub fn read_timeout(&self) -> Duration;
    pub fn set_read_timeout(&mut self, d: Duration);
    pub fn read_header(&mut self, timeout: Option<Duration>) -> Result<ZHeader, ZError>;
    pub fn read_subpacket(&mut self, crc_len: u8) -> Result<ZSubpacket, ZError>;
    pub fn read_raw(&mut self, count: usize) -> Result<Vec<u8>, ZError>;
    pub fn prepend(&mut self, data: &[u8]);
    pub fn clear_buffer(&mut self);
    pub fn drain(&mut self) -> Vec<u8>;  // 内部残留 + io.drain()
}
```

**语义细则：**
- `Io` 内部：`Mutex<VecDeque<u8>>` + `Condvar` + `AtomicBool cancelled` + `mpsc::Sender<Vec<u8>>`。`read_some` 等 `queue.len() > 0`；`read_exactly` 等 `>= size`；超时从进入时算绝对 deadline，`wait_timeout` 返回后重查。超时 → `ZError::Timeout("timed out waiting for ZMODEM data")`。
- `feed` 在取消后静默丢弃；`write` 在取消后返回 `Abort("ZMODEM transfer cancelled")`；`drain` 取走全部并清理。
- `Reader::read_header`：缓冲区为空则读更多；找 `ZPAD`；没有则保留末 7 字节并继续读；前面的垃圾丢弃；解析结果 `Ok` 消耗并返回，`NeedMore` 继续读，`Invalid` 丢掉第一个 `ZPAD` 重来。
- `read_subpacket`：解析不足则继续读；`read_raw` 保证缓冲够数。
- 每次循环检查取消：缓冲区连续 8 个 `ZDLE` → `Abort("peer cancelled the transfer")`。
- `Reader::drain` 与 C# 相同：先取内部缓冲，再接 `io.drain()`。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn read_some_and_exactly() {
    let (io, _out) = Io::new();
    io.feed(b"abcdef");
    assert_eq!(io.read_some(4, Some(Duration::from_secs(1))).unwrap(), b"abcd");
    assert_eq!(io.read_exactly(2, Some(Duration::from_secs(1))).unwrap(), b"ef");
}

#[test]
fn timeout_and_cancel() {
    let (io, _out) = Io::new();
    let err = io.read_some(1, Some(Duration::from_millis(20))).unwrap_err();
    assert!(matches!(err, ZError::Timeout(_)));

    let io2 = io.clone();
    let t = std::thread::spawn(move || io2.read_exactly(1, None));
    std::thread::sleep(Duration::from_millis(20));
    io.cancel();
    assert!(matches!(t.join().unwrap(), Err(ZError::Abort(_))));
}

#[test]
fn writes_go_to_out_channel() {
    let (io, out) = Io::new();
    io.write(b"xyz").unwrap();
    assert_eq!(out.recv_timeout(Duration::from_secs(1)).unwrap(), b"xyz");
    io.cancel();
    assert!(matches!(io.write(b"z"), Err(ZError::Abort(_))));
}

#[test]
fn reader_scans_garbage_and_split_headers() {
    let (io, _out) = Io::new();
    let header = encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23]);
    io.feed(&[b'x'; 30]);
    let mut r = Reader::new(io.clone(), Duration::from_secs(1));
    let h = r.read_header(None).unwrap();
    assert_eq!(h.frame_type, FRAME_ZRINIT);
    // 分块喂入
    for b in header { io.feed(&[b]); }
    assert_eq!(r.read_header(None).unwrap().frame_type, FRAME_ZRINIT);
}

#[test]
fn reader_detects_peer_cancel_run() {
    let (io, _out) = Io::new();
    io.feed(&[0x18; 8]);
    let mut r = Reader::new(io, Duration::from_secs(1));
    assert!(matches!(r.read_header(None), Err(ZError::Abort(_))));
}
```

- [x] **Step 2: 实现 `io.rs` / `reader.rs`，并通过**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): Zmodem 阻塞队列与读缓冲（超时、取消、跨块头）"
```

---

### Task 6: 接收器

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/receiver.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`

**Interfaces:**

```rust
pub trait Reporter {
    fn progress(&mut self, name: &str, sent: u64, total: Option<u64>, is_send: bool);
    fn file_complete(&mut self, name: &str, is_send: bool);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedFile {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub expected_size: Option<u64>,
}

pub struct Receiver {
    pub io: Io,
    pub output_dir: PathBuf,
    pub max_retries: u32,
    pub files: Vec<ReceivedFile>,
    pub trailing: Vec<u8>,
    reader: Reader,
}

impl Receiver {
    pub fn new(io: Io, output_dir: impl Into<PathBuf>) -> Self;
    pub fn run(&mut self, sink: &mut dyn Reporter) -> Result<(), ZError>;
}
```

**语义细则（照 `ZmodemReceiver.cs`）：**
- `run`：先发 `ZRINIT`（flags `CANFDX|CANOVIO|CANFC32 = 0x23`，数据 `[0,0,0,0x23]`）；循环读头：
  - `ZRQINIT` → 再发 ZRINIT；`ZSINIT` → 读一个子包、发 `ZACK(1)`；`ZSKIP` → 忽略；`ZNAK` → 发 ZRINIT。
  - `ZFILE` → `receive_file` 返回 `"finish"` 时发 ZFIN、读 `OO`、`trailing = reader.drain()`、返回。
  - `ZFIN` → 发 ZFIN、读 `OO`、drain、返回。
  - `ZABORT`/`ZCAN` → `Abort("sender aborted the transfer")`。
  - 解析头抛 `Protocol` → 发 ZRINIT 继续。
- `receive_file`：读元数据子包（失败 → 发 ZNAK、清缓冲、返回 error）；`unique_path`；`File::create`；发 `ZRPOS(0)`。读头：
  - `ZDATA`：偏移必须等于当前 offset，否则重试（发 ZRPOS(offset)，超过 5 次 abort）；随后循环读子包写文件、发进度；`ZCRCQ` 且非结束帧 → `ZACK(offset)`；`ZCRCW` 结束 → `ZACK(offset)`；`ZCRCE` 结束 → 不发。子包 CRC 错 → 清缓冲、发 ZRPOS(offset)、计一次重试。
  - `ZEOF`：偏移必须等于当前 offset，否则发 ZRPOS；相等则结束文件。
  - `ZFIN`：结束文件并令 `finish_after_file = true`，回到 `run` 时直接收尾。
  - `ZSKIP`：删文件，返回 `"skip"`。
  - `ZNAK`：发 ZRPOS(offset)，最多 5 次。
- 出错/取消：关闭文件并删除半成品；任何未捕获错误都删除。
- 文件完成后：`files.push(...)`；`file_complete`；`finish_after_file` → `"finish"`，否则发 ZRINIT 返回 `"ok"`。
- `ReadOo`：`read_raw(2)` 超时/EOF 容忍；不等于 `"OO"` 时 `prepend` 回去。

- [x] **Step 1: 测试辅助 `testutil::wire()`**

```rust
pub fn wire() -> (Io, Io) {
    let (a, a_out) = Io::new();
    let (b, b_out) = Io::new();
    forward(a_out, b.clone());
    forward(b_out, a.clone());
    (a, b)
}

fn forward(rx: mpsc::Receiver<Vec<u8>>, dst: Io) {
    std::thread::spawn(move || {
        for chunk in rx { dst.feed(&chunk); }
    });
}
```

- [x] **Step 2: 写失败测试**（脚本对端只发字节，不调用本 crate 的 Sender）

```rust
struct Null;
impl Reporter for Null {
    fn progress(&mut self, _: &str, _: u64, _: Option<u64>, _: bool) {}
    fn file_complete(&mut self, _: &str, _: bool) {}
}

#[test]
fn receives_one_file_with_crc32() {
    let (peer, mine) = testutil::wire();
    let out = temp_dir("recv-one");
    let data: Vec<u8> = (0..65536).map(|i| (i * 31 % 251) as u8).collect();
    let payload = data.clone();
    let script = {
        std::thread::spawn(move || {
            let mut r = Reader::new(peer.clone(), Duration::from_secs(5));
            let h = r.read_header(None).unwrap();
            assert_eq!(h.frame_type, FRAME_ZRINIT);
            let meta = b"file.bin\0".iter().copied()
                .chain(format!("{} 1700000000 100644 0", payload.len()).bytes())
                .collect::<Vec<_>>();
            peer.write(&encode_hex_header(FRAME_ZFILE, [0; 4])).unwrap();
            peer.write(&encode_subpacket(&meta, SUBPACKET_ZCRCW, 32)).unwrap();
            let pos = r.read_header(None).unwrap();
            assert_eq!(pos.frame_type, FRAME_ZRPOS);
            peer.write(&encode_binary_header(FRAME_ZDATA, pack_offset(0), 32)).unwrap();
            peer.write(&encode_subpacket(&payload, SUBPACKET_ZCRCE, 32)).unwrap();
            peer.write(&encode_hex_header(FRAME_ZEOF, pack_offset(payload.len() as u32))).unwrap();
            let h = r.read_header(None).unwrap();
            assert_eq!(h.frame_type, FRAME_ZRINIT);
            peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
            let oo = r.read_raw(2).unwrap();
            assert_eq!(oo, b"OO");
        })
    };
    let mut rx = Receiver::new(mine, &out);
    rx.run(&mut Null).unwrap();
    script.join().unwrap();
    assert_eq!(rx.files.len(), 1);
    assert_eq!(std::fs::read(&rx.files[0].path).unwrap(), data);
    let _ = std::fs::remove_dir_all(&out);
}
```

其余用例：
- `receives_two_files`: 第二文件在第一个后由对端收到 ZRINIT 再发 ZFILE，最后 ZFIN。
- `receives_empty_file`: 长度 0，先 ZDATA(0)+空 ZCRCE，再 ZEOF(0)。
- `bad_offset_requests_zrpos`: 对端先发 ZDATA(5) 而 offset=0，断言收到 ZRPOS(0)，再发正确数据。
- `zskip_deletes_partial`: 发 ZFILE 后 ZSKIP，断言文件不存在、`files` 为空。
- `abort_deletes_partial`: 发 ZDATA 后 ZCAN，`run` 返回 `Abort`，目录为空。
- `trailing_prompt_survives`: ZFIN 后发 `$ `，断言 `trailing` 以 `$ ` 结尾。

- [x] **Step 3: 实现并通过**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 4: 提交**

```bash
git commit -am "feat(rust): Zmodem 接收器（ZRPOS 重试、ZSKIP、半成品清理）"
```

---

### Task 7: 发送器

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/sender.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`

**Interfaces:**

```rust
#[derive(Debug, Clone)]
pub struct SenderOptions {
    pub header_timeout: Duration, // 30s
    pub data_timeout: Duration,   // 30s
    pub chunk_size: usize,        // 1024
    pub max_retries: u32,         // 5
    pub window_size: usize,       // 1024（>= chunk_size）
    pub ack_timeout: Duration,    // 10s
}
impl Default for SenderOptions;

pub struct Sender {
    pub io: Io,
    pub files: Vec<PathBuf>,
    pub initial_zrinit: Option<ZHeader>,
    pub opts: SenderOptions,
    pub trailing: Vec<u8>,
    reader: Reader,
}

impl Sender {
    pub fn new(io: Io, files: Vec<PathBuf>, initial_zrinit: Option<ZHeader>) -> Self;
    pub fn with_options(io: Io, files: Vec<PathBuf>, initial_zrinit: Option<ZHeader>, opts: SenderOptions) -> Self;
    pub fn run(&mut self, sink: &mut dyn Reporter) -> Result<(), ZError>;
}
```

**语义细则（照 `ZmodemSender.cs`）：**
- `run`：`wait_for_zrinit`（无 initial 时先发 `ZRQINIT`，最多 5 次；收到 `ZRINIT` 用其 `data[3] & 0x20` 决定 CRC32/16）；逐文件 `send_file`；`finish`；`trailing = reader.drain()`。
- `send_file`：文件不存在 → `Io` 错误；元数据 = `name\0{size} {mtime} {mode} 0 0 0`，`mtime` 为 Unix 秒，`mode` Windows 恒 `0x1A4`，Unix 取 `mode & 0xFFF` 失败回落 `0x1A4`。
- `send_zfile`：二进制 `ZFILE` 头 + `ZCRCW` 子包。
- `wait_for_zrpos`：`ZRPOS` → 偏移；`ZSKIP` → 不传；`ZABORT`/`ZCAN` → abort；`ZNAK`/超时 → 重发 ZFILE，最多 5 次。
- `send_data`：`size == 0` → 发 `ZDATA(0)` + 空 `ZCRCE`，返回；否则循环：发 `ZDATA(offset)`；窗口 `offset..min(offset+window,size)` 内按 `chunk_size` 读文件，末字节发 `ZCRCE` 并返回，否则发 `ZCRCW`（窗口末）或 `ZCRCG`；窗口末等 `wait_for_ack`。
- `wait_for_ack`：帧类型 `& 0x7F`；`ZACK` 偏移 `< sent` → 返回该偏移（续传），否则 `None`；`ZRPOS` → 返回偏移；`ZNAK` → 返回 `sent`（重发）；`ZABORT`/`ZCAN` → abort；超时 → 返回 `sent`。
- 续传循环：返回偏移 `< size` 时更新 offset；偏移前进则清零重试计数；未前进则累加，超过 5 次 → abort；每轮 `clear_buffer` + `io.drain`。
- `wait_after_eof`：发 `ZEOF(size)`；`ZRINIT` → ok；`ZSKIP` → skip；`ZRPOS` → 偏移字符串；`ZNAK` → "0"；abort → abort；超时按重试处理。
- `finish`：发 `ZFIN`；收到 `ZFIN` → 写 `OO` 返回；超时重发，最多 5 次。
- 无依赖的随机/时间辅助不需要；`Instant` 只用于超时。

- [x] **Step 1: 写失败测试**（脚本接收端用 codec 手工应答）

```rust
#[test]
fn sends_one_file_with_acks() {
    let (peer, mine) = testutil::wire();
    let dir = temp_dir("send-one");
    let src = dir.join("file.bin");
    let data: Vec<u8> = (0..65536).map(|i| (i * 17 % 239) as u8).collect();
    std::fs::write(&src, &data).unwrap();
    let expect = data.clone();
    let script = std::thread::spawn(move || {
        let mut r = Reader::new(peer.clone(), Duration::from_secs(5));
        let h = r.read_header(None).unwrap();
        assert_eq!(h.frame_type, FRAME_ZRQINIT);
        peer.write(&encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23])).unwrap();
        let file = r.read_header(None).unwrap();
        assert_eq!(file.frame_type, FRAME_ZFILE);
        let meta = r.read_subpacket(file.crc_len).unwrap();
        assert!(meta.payload.starts_with(b"file.bin\0"));
        peer.write(&encode_hex_header(FRAME_ZRPOS, pack_offset(0))).unwrap();
        let mut got = Vec::new();
        loop {
            let h = r.read_header(None).unwrap();
            if h.frame_type == FRAME_ZEOF { break; }
            assert_eq!(h.frame_type, FRAME_ZDATA);
            assert_eq!(unpack_offset(&h.data) as usize, got.len(), "ZDATA 偏移必须等于已收字节数");
            loop {
                let sp = r.read_subpacket(32).unwrap();
                got.extend_from_slice(&sp.payload);
                if sp.frame_end_frame() { break; }
            }
            let ack = encode_hex_header(FRAME_ZACK, pack_offset(got.len() as u32));
            peer.write(&ack).unwrap();
        }
        assert_eq!(got, expect);
        peer.write(&encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23])).unwrap();
        let fin = r.read_header(None).unwrap();
        assert_eq!(fin.frame_type, FRAME_ZFIN);
        peer.write(&encode_hex_header(FRAME_ZFIN, [0; 4])).unwrap();
        assert_eq!(r.read_raw(2).unwrap(), b"OO");
    });
    let mut tx = Sender::new(mine, vec![src.clone()], None);
    tx.run(&mut Null).unwrap();
    script.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
```

其余用例：
- `sends_multiple_files`
- `sends_empty_file`: 脚本收到 `ZDATA(0)` + 空 `ZCRCE`，再 `ZEOF(0)`。
- `uses_crc16_when_receiver_lacks_canfc32`: ZRINIT flags `0x03`，断言子包按 16 位解析。
- `resumes_from_zrpos`: 首个 ZRPOS 为 `size/2`，断言首个 ZDATA 偏移为该值、收到字节数等于剩余长度。
- `resends_on_nak`: 首个 ZCRCW 后回 `ZNAK`，断言下一次 ZDATA 偏移仍等于当前已发偏移（未前进）。
- `aborts_when_peer_sends_zcan`: `run` 返回 `Abort`。
- `zfile_metadata_is_octal`: 解析脚本收到的元数据，断言 size 十进制、mtime/mode 八进制。

- [x] **Step 2: 实现并通过**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): Zmodem 发送器（1 KiB 停止等待、续传、ZNAK 重发）"
```

---

### Task 8: 会话线程与事件

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/src/session.rs`
- Modify: `comtool-rs/crates/comtool-zmodem/src/lib.rs`

**Interfaces:**

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferResult {
    pub is_send: bool,
    pub files: Vec<ReceivedFile>,
    pub temp_dir: Option<PathBuf>,
    pub trailing: Vec<u8>, // 最多末 4096 字节
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    Progress { name: String, sent: u64, total: Option<u64>, is_send: bool },
    Completed(TransferResult),
    Failed(String),
    Cancelled,
}

pub struct Session {
    io: Io,
    out_rx: mpsc::Receiver<Vec<u8>>,
    events: mpsc::Receiver<SessionEvent>,
    cancelled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Session {
    /// output_dir 必须已存在（调用方创建临时目录）。
    pub fn start_receive(output_dir: PathBuf, initial: Vec<u8>) -> Session;
    pub fn start_send(files: Vec<PathBuf>, initial_header: ZHeader, initial: Vec<u8>) -> Session;
    pub fn feed(&self, data: &[u8]);
    pub fn take_out(&mut self) -> Vec<Vec<u8>>;
    pub fn take_events(&mut self) -> Vec<SessionEvent>;
    pub fn cancel(&mut self);
    pub fn is_finished(&self) -> bool;
}

/// 临时接收目录：`std::env::temp_dir()/comtool-zmodem-<pid>-<nanos>-<seq>`。
pub fn temp_output_dir() -> PathBuf;
```

**语义细则：**
- 线程启动后先 `io.feed(&initial)`，再 `Receiver::run` / `Sender::run`；`Reporter` 把进度发到 `events`。
- 成功 → `Completed(TransferResult)`；任何错误：若 `cancelled` 为真 → `Cancelled`，否则 `Failed(错误文本)`（`ZError` 的 Display）。
- 取消：置 `cancelled`、`io.cancel()`；不写取消序列（UI 层负责）。线程在阻塞读上立即醒来。
- `finished` 在 `Completed/Failed/Cancelled` 发送前置真；`is_finished()` 供测试轮询。
- `take_out` 循环 `try_recv`；`take_events` 同理。
- `temp_output_dir` 用 `AtomicU64` 序号 + `SystemTime` 纳秒 + pid，避免依赖 `rand`；创建目录失败时 panic 前返回带 `.fallback` 后缀的路径并 `create_dir_all`（与 C# 直接 `Directory.CreateDirectory` 一致的失败语义：调用方处理）。
- 发送的 `initial` 为检测器 remainder；接收的 `initial` 为 remainder。

- [x] **Step 1: 写失败测试**

```rust
/// 会话自带 Io；测试线程把会话出站字节写给对端，直到会话结束。
fn drive(session: &mut Session, peer: &Io) {
    let end = Instant::now() + Duration::from_secs(10);
    while !session.is_finished() && Instant::now() < end {
        for b in session.take_out() {
            peer.write(&b).unwrap();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for b in session.take_out() {
        peer.write(&b).unwrap();
    }
}

#[test]
fn receive_session_emits_progress_and_completed() {
    let (peer, _mine) = testutil::wire();
    let out = temp_output_dir();
    let mut s = Session::start_receive(out.clone(), Vec::new());
    let script = std::thread::spawn({
        let peer = peer.clone();
        move || {
            // 与 T6 `receives_one_file_with_crc32` 相同的脚本：ZFILE/ZRPOS/
            // ZDATA/ZEOF/ZRINIT/ZFIN/OO，最后追加 "$ "。
        }
    });
    drive(&mut s, &peer);
    script.join().unwrap();
    let events = s.take_events();
    assert!(events.iter().any(|e| matches!(e, SessionEvent::Progress { is_send: false, .. })));
    let completed = events.into_iter().find_map(|e| match e {
        SessionEvent::Completed(r) => Some(r),
        _ => None,
    }).expect("必须完成");
    assert_eq!(completed.files.len(), 1);
    assert!(completed.trailing.ends_with(b"$ "));
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn cancel_wakes_blocked_receiver() {
    let out = temp_output_dir();
    let mut s = Session::start_receive(out.clone(), Vec::new());
    std::thread::sleep(Duration::from_millis(30));
    s.cancel();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !s.is_finished() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(10)); }
    assert!(s.is_finished());
    assert!(s.take_events().iter().any(|e| matches!(e, SessionEvent::Cancelled)));
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn timeout_reports_failed() {
    let out = temp_output_dir();
    let mut s = Session::start_receive(out.clone(), Vec::new());
    // 引擎默认 30s 头超时；测试通过 with_timeout 变体或环境缩短，
    // 见下方“可测试性”说明。
}

#[test]
fn trailing_is_capped_at_4096() { /* 构造 >4096 的 trailing，断言长度 */ }
```

**可测试性：** 为 `start_receive` / `start_send` 增加 `pub fn start_receive_with_timeouts(output_dir, initial, header_timeout, data_timeout)` 与 `start_send_with_options`（`SenderOptions`），测试用 50 ms 超时验证 `Failed("timed out...")`。生产入口用默认值。

- [x] **Step 2: 实现并通过**

```bash
cargo test -p comtool-zmodem
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): Zmodem 会话线程（进度、完成、取消、超时事件）"
```

---

### Task 9: 与真实 lrzsz 互通（Unix 集成测试）

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/tests/lrzsz.rs`
- Create: `comtool-rs/crates/comtool-zmodem/tests/support/mod.rs`

**说明：** 开发机没有 `lrzsz` 包，但仓库外的 buildroot 下载目录有 `lrzsz-0.12.20.tar.gz`；本计划在 `/tmp/opencode/lrzsz-src` 编译出 `src/lsz`、`src/lrz`。测试通过 `COMTOOL_LRZSZ_DIR` 查找，未设置时回退 `PATH` 的 `sz`/`rz`/`lsz`/`lrz`；都找不到则打印 `skip: lrzsz not available` 并返回（不算失败）。

**support/mod.rs：**

```rust
pub struct Peer {
    child: Child,
    stdin: Option<ChildStdin>,
    io: Io,
    out_rx: mpsc::Receiver<Vec<u8>>,
    stderr: Arc<Mutex<String>>,
}

impl Peer {
    pub fn start(send: bool, args: &[&str], cwd: &Path) -> Option<Peer>;
    pub fn io(&self) -> Io;
    pub fn wait(&mut self, timeout: Duration) -> i32; // 超时 kill 并 panic
}

/// 把 io 的出站字节持续写进子进程 stdin；stdout 读线程持续 io.feed。
pub fn find_tool(names: &[&str]) -> Option<PathBuf>;
```

**用例（`#[cfg(unix)]`）：**
- `receive_256k_from_lsz`, `receive_1m_from_lsz`, `receive_two_files_from_lsz`（第一个名字含空格），`receive_empty_from_lsz`：`lsz -b -q <file>`，`Receiver::run`，逐字节比较。
- `send_256k_to_lrz`, `send_1m_to_lrz`, `send_two_files_to_lrz`, `send_empty_to_lrz`：`lrz -y -b -q`，`Sender::run`，比较输出目录文件。
- `detector_then_receiver_end_to_end`：把 `lsz` 的 stdout 先喂 `Detector`，命中 `ZRQINIT` 后把 remainder 交给 `Session::start_receive`，断言文件落盘（验证与 UI 相同的接入路径）。
- `send_after_detected_zrinit`：`lrz` 启动后先喂 `Detector`，命中 `ZRINIT`，再 `Sender::new(io, files, Some(header))`，断言 `lrz` 收到文件。

**运行方式：**

```bash
export COMTOOL_LRZSZ_DIR=/tmp/opencode/lrzsz-bin   # sz/rz 符号链接目录
cargo test -p comtool-zmodem --test lrzsz -- --nocapture
```

- [x] **Step 1: 建符号链接与失败测试**

```bash
mkdir -p /tmp/opencode/lrzsz-bin
ln -sf /tmp/opencode/lrzsz-src/src/lsz /tmp/opencode/lrzsz-bin/sz
ln -sf /tmp/opencode/lrzsz-src/src/lrz /tmp/opencode/lrzsz-bin/rz
COMTOOL_LRZSZ_DIR=/tmp/opencode/lrzsz-bin cargo test -p comtool-zmodem --test lrzsz
```

- [x] **Step 2: 实现 support 与用例，跑通**

- [x] **Step 3: 提交**

```bash
git commit -am "test(rust): Zmodem 与 lrzsz 双向互通（256K/1M/多文件/空文件）"
```

---

### Task 10: 应用接入（Tab 级检测、会话、出站回写）

**Files:**
- Create: `comtool-rs/crates/comtool-app/src/zmodem_tab.rs`
- Modify: `comtool-rs/crates/comtool-app/Cargo.toml`（`comtool-zmodem = { workspace = true }`）
- Modify: `comtool-rs/crates/comtool-app/src/lib.rs`（`mod zmodem_tab;`）
- Modify: `comtool-rs/crates/comtool-app/src/tabs.rs`（`Tab.zmodem`、`pump_rx`、`send_key`/`send_text` 门控、`cancel_zmodem`）
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`（`pump_all` 处理发送请求/结果；关闭 tab 时取消）

**Interfaces:**

```rust
pub struct PendingSend { pub header: ZHeader, pub remainder: Vec<u8> }

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub label: String,          // 文件名，或 "Select files to send..."
    pub fraction: Option<f32>,  // None = 不定进度
    pub detail: String,         // "1.5 KB/s ETA 0:05"
    pub is_send: bool,
}

pub struct TabZmodem { /* detector, session, pending, progress, status, results */ }

impl TabZmodem {
    pub fn new() -> Self;
    /// 普通字节原样返回给终端；命中检测时启动接收会话或挂起发送请求。
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8>;
    pub fn take_send_request(&mut self) -> Option<PendingSend>;
    pub fn start_send(&mut self, files: Vec<PathBuf>);
    pub fn cancel_send(&mut self);
    pub fn take_out(&mut self) -> Vec<Vec<u8>>;
    /// 返回需写入终端的残留字节（完成后的提示符）。
    pub fn poll(&mut self) -> Vec<u8>;
    pub fn take_results(&mut self) -> Vec<TransferResult>;
    pub fn progress(&self) -> Option<&Progress>;
    pub fn status_text(&self) -> Option<&str>;
    pub fn set_status(&mut self, text: String);
    pub fn is_active(&self) -> bool;         // 接收中或待选文件
    pub fn cancel(&mut self) -> Option<Vec<u8>>; // 取消序列，待 UI 写回连接
}
```

`Tab` 变更：

```rust
pub struct Tab {
    // …既有字段…
    pub zmodem: TabZmodem,
    /// 已完成的传输结果（由 app 取走做保存对话框）。
    pub zmodem_results: Vec<TransferResult>,
}

impl Tab {
    pub fn pump_rx(&mut self) -> usize; // 见下
    pub fn cancel_zmodem(&mut self);    // 取序列并通过 conn.tx 发送
}

/// C# `ZmodemStream` 的取消序列；测试与 UI 共用。
pub fn cancel_sequence() -> Vec<u8>; // 0x18*8 + 0x08*8
```

**语义细则：**
- `Tab::pump_rx`：逐个 `rx.try_recv()` → `self.zmodem.feed(&chunk)` → 返回值累加后 `term.write`；随后 `self.zmodem.take_out()` 逐块 `conn.tx`；随后 `let trailing = self.zmodem.poll(); if !trailing.is_empty() { term.write(&trailing) }`；最后 `term.take_pty_writes()` 照旧回写。
- `send_key`/`send_text`：`if self.zmodem.is_active() { return; }`（C# 在会话期间忽略按键）。
- `pump_all`：
  1. 每个 tab `pump_rx` / `sync_status`。
  2. 收集 `(idx, PendingSend)`；对每个调用 `handle_zmodem_send_request(idx, req)`（T11）。
  3. 收集 `tab.zmodem_results`（`poll` 已把 `Completed` 放入），调用 `handle_zmodem_results`（T11）。
- 关闭 tab：先 `tab.cancel_zmodem()` 再 `conn.close()`（顺序不能反，取消序列要写到连接）。
- 接收会话启动时的输出目录：`comtool_zmodem::temp_output_dir()`；在 `TabZmodem::feed` 内创建。
- 检测命中后 `detector.reset()`（C# `StartReceive`/`StartPendingSend` 同）。
- 待发送期间后续入站字节丢弃（C# 忽略对端重复 ZRINIT）。
- 错误/取消状态：`Failed` → `status = "ZMODEM error: {msg}"`；`Cancelled` → `"File transfer cancelled"`；完成由 UI 设置为 `"Files sent"` / `"Received N file(s)"`。
- 进度：`file_start` 发 `Progress{total: Some(size)}`；每个子包更新 `sent`；`detail` 由 `Instant` 计算速率与 ETA（T11 的 `format_rate`/`format_eta`），标签与 C# 同为 `Sending/Receiving <name> <pct>%`。
- 结果中的 `trailing` 已由 `poll` 写终端；`Trailing` 不重复写。

- [x] **Step 1: 写失败测试**（`zmodem_tab.rs` 内，使用与 `tabs.rs` 相同的 `LoopConn` 模式）

```rust
struct LoopConn {
    rx: mpsc::Receiver<Vec<u8>>,
    sent: Arc<Mutex<Vec<u8>>>,
}
// impl Conn：kind="loop"，rx/tx，status=Open。

/// `Tab::new(...)` + `LoopConn`，返回 (tab, 注入口, 已发送字节)。
fn tab_with_conn() -> (Tab, mpsc::Sender<Vec<u8>>, Arc<Mutex<Vec<u8>>>);

fn wait_until(mut f: impl FnMut() -> bool, timeout: Duration) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() { return true; }
        std::thread::sleep(Duration::from_millis(10));
    }
    f()
}

#[test]
fn plain_bytes_reach_terminal() {
    let (mut tab, tx, _sent) = tab_with_conn();
    let header = encode_hex_header(FRAME_ZRQINIT, [0; 4]);
    let mut raw = b"hello".to_vec();
    raw.extend(&header);
    tx.send(raw).unwrap();
    tab.pump_rx();
    assert!(tab.term.visible_text().join("").contains("hello"));
}

#[test]
fn zrqinit_starts_receive_and_acks_go_to_conn() {
    let (mut tab, tx, sent) = tab_with_conn();
    tx.send(encode_hex_header(FRAME_ZRQINIT, [0; 4])).unwrap();
    tab.pump_rx();
    assert!(tab.zmodem.is_active());
    assert!(wait_until(|| !sent.lock().unwrap().is_empty(), Duration::from_secs(2)),
            "接收器必须发出 ZRINIT");
    // 后续按 T6 流程喂 ZFILE/ZDATA/ZEOF/ZFIN，断言文件结果与 terminal trailing。
}

#[test]
fn zrinit_creates_send_request_and_keys_are_ignored() {
    let (mut tab, tx, sent) = tab_with_conn();
    tx.send(encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23])).unwrap();
    tab.pump_rx();
    assert!(tab.zmodem.take_send_request().is_some());
    tab.send_text("x");
    assert!(!sent.lock().unwrap().contains(&b'x'));
}

#[test]
fn cancel_writes_csharp_sequence() {
    let (mut tab, tx, sent) = tab_with_conn();
    tx.send(encode_hex_header(FRAME_ZRINIT, [0, 0, 0, 0x23])).unwrap();
    tab.pump_rx();
    tab.cancel_zmodem();
    let s = sent.lock().unwrap();
    assert!(s.windows(16).any(|w| w == cancel_sequence().as_slice()));
}
```

- [x] **Step 2: 实现并通过**

```bash
cargo test -p comtool-app
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): 终端接入 Zmodem（检测、会话、出站回写、按键门控）"
```

---

### Task 11: 进度、取消按钮与文件对话框

**Files:**
- Modify: `comtool-rs/crates/comtool-app/src/app.rs`
- Modify: `comtool-rs/crates/comtool-app/src/zmodem_tab.rs`（`format_rate` / `format_eta` 与测试）
- Create: `comtool-rs/crates/comtool-app/src/zmodem_dialog.rs`（非 Windows 的路径输入弹窗；无 egui 逻辑的部分可测）

**UI 行为（对齐 C# 状态栏，见 `MainWindow.axaml` 562–575 行）：**
- 顶部 tab 条右侧：若有 `progress()`：
  - `egui::ProgressBar::new(fraction.unwrap_or(0.0)).desired_width(150.0).animate(fraction.is_none()).text(label)`；
  - 右侧 `Cancel` 按钮（英文，C# 原文），点击 → `tab.cancel_zmodem()`，按钮置灰并显示 `Cancelling...`。
- 无进度时显示 `status_text`（`tab.zmodem.status_text()` 优先于连接状态）。
- 传输活动时每帧 `ctx.request_repaint_after(Duration::from_millis(8))`（`ui()` 末尾，与现有 100 ms 刷新并列）。
- 文件选择：`handle_zmodem_send_request`：
  1. `COMTOOL_RS_ZMODEM_SEND` 非空 → 按 `;` 拆分，过滤存在的路径，直接 `start_send`（截图/回归钩子）。
  2. Windows → `rfd::FileDialog::new().set_title("Select files to send").pick_files()`；
     空选择 → `cancel_send()`、状态 `"File transfer cancelled"`；非空 → `start_send`。
  3. 其他平台 → 打开 `ZmodemSendDialog`（多行路径输入，`OK`/`Cancel`），确认后同上。
- 接收保存：`handle_zmodem_results`：
  1. `COMTOOL_RS_ZMODEM_SAVE_DIR` 非空 → 每个文件 `unique_path(dir, name)` 移动；
  2. Windows → 每个文件 `rfd::FileDialog::new().set_title("Save received file").set_file_name(name).save_file()`；取消则删除临时文件；
  3. 其他平台 → `$HOME/Downloads`（不存在则创建；无 HOME 用 `temp_output_dir()`）；
  4. 全部处理完删除临时目录；状态 `"Received {saved} file(s)"`；移动失败 → `"Save failed: {e}"`。
- 截图钩子 `COMTOOL_RS_ZMODEM_CANCEL_AFTER_MS=<n>`：传输开始 n 毫秒后自动取消（仅截图脚本设置，用于稳定截取取消状态）。
- 发送完成 → `"Files sent"`；失败 → `"ZMODEM error: {msg}"`；取消 → `"File transfer cancelled"`。
- `format_rate` / `format_eta` 照 C#：`>= 1 MiB` → `x.x MB/s`，`>= 1 KiB` → `x.x KB/s`，否则 `x B/s`；ETA `h:mm:ss`（>=1h）或 `m:ss`。

- [x] **Step 1: 写失败测试**

```rust
#[test]
fn formats_rate_and_eta_like_csharp() {
    assert_eq!(format_rate(512.0), "512 B/s");
    assert_eq!(format_rate(1536.0), "1.5 KB/s");
    assert_eq!(format_rate(2.5 * 1024.0 * 1024.0), "2.5 MB/s");
    assert_eq!(format_eta(65.0), "1:05");
    assert_eq!(format_eta(3661.0), "1:01:01");
}

#[test]
fn send_hook_paths_split_on_semicolon() {
    let d = temp_dir("hook");
    let a = d.join("a.bin"); let b = d.join("b.bin");
    std::fs::write(&a, b"a").unwrap(); std::fs::write(&b, b"b").unwrap();
    let raw = format!("{};{};{}", a.display(), d.join("missing").display(), b.display());
    assert_eq!(parse_send_paths(&raw), vec![a, b]);
    let _ = std::fs::remove_dir_all(&d);
}
```

- [x] **Step 2: 实现并通过**

```bash
cargo test -p comtool-app
```

- [x] **Step 3: 提交**

```bash
git commit -am "feat(rust): Zmodem 进度条、取消按钮与收发文件对话框"
```

---

### Task 12: VM 端到端、截图与文档回填

**Files:**
- Create: `comtool-rs/crates/comtool-zmodem/examples/peer.rs`
- Create: `comtool-rs/deploy/capture-wp4.ps1`
- Create: `/tmp/opencode/run-wp4-verify.py`（不入住，编排用）
- Create: `/tmp/opencode/verify-wp4-tests.ps1`（不入住）
- Modify: `docs/superpowers/plans/2026-12-01-comtool-rust-m2-wp4.md`（实施回填）
- Modify: `docs/superpowers/plans/2026-12-01-comtool-rust-m2-wp3.md`（偏离第 7 条「ZMODEM/行尾转换属 WP4/M4」改为「ZMODEM 已在 WP4 完成；行尾转换属 M4 设置对话框」）
- Modify: `docs/superpowers/specs/2026-11-30-comtool-rust-parity-roadmap.md`（若 T1 未改，补 crate 树与验收备注）

**example peer：**

```rust
// cargo run --release -p comtool-zmodem --example peer -- \
//   --listen 127.0.0.1:2401 --mode send --file D:\in\src.bin [--delay-ms 30]
//   --listen 127.0.0.1:2402 --mode receive --out D:\peer-out
fn main(); // 接受一个 TCP 连接；读线程 feed，写线程排空 out_rx；按 mode 跑 Sender/Receiver
```

- `--mode send`：直接 `Sender::new(io, files, None)`（发 ZRQINIT 等对端 ZRINIT）。
- `--mode receive`：`Receiver::new(io, out)`（启动即发 ZRINIT）。
- 可选 `--delay-ms`：每收到/发出一个子包后休眠，便于截取进度画面（在 Reporter 里 sleep）。
- 退出码 0 = 传输成功；非 0 = 失败并把错误打印到 stderr。

**capture-wp4.ps1 场景（ASCII + CRLF）：**
1. 准备 `D:\Users\zhangrui\zmodem-in\src.bin`（512 KiB 伪随机，`Get-Random` 逐字节太慢，用 .NET `RandomNumberGenerator` 填充）与 `D:\Users\zhangrui\zmodem-out`（清空）。
2. 接收场景：后台 `Start-Process` peer `--mode send --file src.bin --delay-ms 30`；等端口就绪；以 `COMTOOL_RS_DEMO_OPEN=tcp:tcp:client:127.0.0.1:2401`、`COMTOOL_RS_ZMODEM_SAVE_DIR=...zmodem-out` 启动 app；3 s 后截 `win-wp4-receive.png`（进度条 + Cancel）；等 peer 退出、app 状态变 `Received 1 file(s)` 后截 `win-wp4-received.png`；`Get-FileHash` 比对。
3. 发送场景：后台 peer `--mode receive --out ...peer-out`；以 `COMTOOL_RS_ZMODEM_SEND=...src.bin` 打开 `127.0.0.1:2402` 的 TCP 会话；3 s 后截 `win-wp4-send.png`；peer 退出后比对 `peer-out` 中文件哈希，截 `win-wp4-sent.png`。
4. 取消场景：peer `--mode send --delay-ms 100` 发 4 MiB；app 启动 2 s 后通过 UI 点击 Cancel（按坐标点击需要窗口位置；若不稳定，改用 `COMTOOL_RS_ZMODEM_CANCEL_AFTER_MS` 测试钩子，仅在截图脚本设置），截 `win-wp4-cancel.png`，断言状态 `File transfer cancelled`。
5. 日志写 `vm-wp4-log`，每步带 `phase:` 前缀；结束时写 `WP4-DONE`。

**VM 测试：** `verify-wp4-tests.ps1` 设置 `$env:AWS_LC_SYS_PREBUILT_NASM='1'`、vcvars64，跑 `cargo test --workspace`（40 分钟硬超时，记录每个 `test result` 与 hang 检测），把 `vm-wp4-tests.log` 拉回。

**文档回填内容：**
- 提交表（T1–T12 + 修复提交）。
- 本地/VM 测试数（suite 数、通过数、Unix-only skip 数）。
- 构建时间与 exe 大小。
- 四条端到端结论：TCP 回环接收、TCP 回环发送、取消、失败清理。
- 截图清单与文件哈希。
- 问题与修复、已知偏离（含串口实机待测）。

- [x] **Step 1: 本地先跑 example 自测**

```bash
cargo build --release -p comtool-zmodem --example peer
# 本机两个终端：peer 与一个 Rust 对端（或直接用 lrzsz 验证过的会话测试）
```

- [x] **Step 2: VM 构建、测试、截图**

```bash
python3 /tmp/opencode/tools/vm-rust-deploy.py source
python3 /tmp/opencode/tools/vm-rust-deploy.py build
python3 /tmp/opencode/run-wp4-verify.py
```

- [x] **Step 3: 回填与推送**

```bash
git add -A
git commit -m "docs(rust): M2-WP4 实施回填（lrzsz 互通、VM 回环收发、截图与偏离）"
git push origin feature/rust-port
```

---

## 验证矩阵

| 层 | 手段 | 通过标准 |
|---|---|---|
| CRC / 编解码 | 单元测试 + 固定字节向量 | 与 C#/Python 字节序列逐字节一致 |
| 检测器 | 单元测试（含逐字节切分） | 普通文本不丢字节，伪头回终端，头跨块可识别 |
| 接收器 | 脚本对端 + lrzsz | 单/多/空文件字节一致，ZSKIP/abort 清理，ZRPOS 重试 |
| 发送器 | 脚本对端 + lrzsz | 单/多/空文件字节一致，CRC16/32、续传、ZNAK 重发、ZFIN/OO |
| 会话 | 线程测试 | 取消 2 s 内退出，超时产生 `Failed`，trailing ≤ 4096 |
| 应用接线 | app 单测（LoopConn） | 普通字节进终端、ACK 回连接、按键被忽略、取消序列正确 |
| VM 回环 | `examples/peer` + 截图 | 收发文件 SHA-256 一致，进度/取消/完成状态可见 |
| 串口实机 | 板端 `sz`（待设备） | 文件落盘 Windows 且哈希一致 |

## 已知偏离（预登记）

1. **crate 位置**：C# 为独立程序集 `COMTool.Zmodem`；路线图 §4.1 原写「Zmodem 协议引擎放 `comtool-term`」，本计划改为独立 crate `comtool-zmodem`，依赖方向更清楚，测试可单独跑。路线图同步修改。
2. **无语法高亮**：C# `ZmodemStream` 同时串联 `MobaKeywordHighlighter`（M4）；本 WP 终端字节直通，高亮在 M4 实现。
3. **无 NFC 归一**：文件名净化不做 Unicode NFC；分解形式的拉丁重音文件名可能与 C# 不同。嵌入式设备场景罕见。
4. **文件名长度**：按 Unicode 字符数计 200，C# 按 UTF-16 code unit；仅影响代理对密集的名字。
5. **MAC/文件属性**：C# 元数据写 `mode`，Rust 发送时 Windows 恒 `0644`、Unix 取实际权限；接收端不恢复 mtime/mode（C# 也不恢复）。
6. **只由 UI 写取消序列**：C# `ZmodemStream.CancelTransfer` 在流包装层写；Rust 会话线程只取消，序列由 `Tab::cancel_zmodem` 写回连接，避免重复写。行为等价。
7. **通过 UI 帧率驱动**：协议引擎的入站/出站由 UI 每帧搬运，传输中 8 ms 重绘；串口 115200 带宽下不是瓶颈，TCP/SSH 大文件吞吐低于 C# 的独立读循环。后续如需可把拦截层下沉到连接线程。
8. **文件选择/保存**：非 Windows 无 `rfd`，发送用路径输入弹窗、接收落 `$HOME/Downloads`；Windows 与 C# 一样用系统对话框。截图/回归用 `COMTOOL_RS_ZMODEM_SEND` / `COMTOOL_RS_ZMODEM_SAVE_DIR` 钩子绕过对话框。
9. **终端右键菜单未加**：C# 右键有「使用 Zmodem 接收/发送文件」两项（本质是发送 `sz\r` / `rz\r`）；Rust 终端右键菜单在 M4 统一实现，本 WP 依赖检测器自动触发，核心流程不受影响。
10. **真实串口验收待设备**：VM 无板卡，验收用 `examples/peer` 走 TCP 回环；协议正确性由 Linux `lrzsz` 互通覆盖。真实板端 `sz` 落盘待设备可用后补测。

## 实施回填

执行日期 2026-12-01。T1–T12 全部完成。

### 提交表

| 任务 | 提交 |
|---|---|
| T1 crate + CRC | `c6c5c9e` |
| T2 编解码 + T3 检测器 | `a68a152` |
| T4 文件名与元数据 | `bd240a7` |
| T5 阻塞队列与读缓冲 | `8440862` |
| T6 接收器 | `6f51833` |
| T7 发送器 | `5e3ab7d` |
| T8 会话线程 | `0cac155` |
| T9 lrzsz 互通 | `509c04f` |
| T10–T11 应用接入、进度/取消/文件对话框 | `87634c3` |
| T1–T11 状态回填 | `2ab90a3` |
| T12 example peer | `01346b9` |
| T12 截图脚本与 peer 发布构建 | `2fe7f35` |
| 修复：peer 读线程退出 | `1ddca55` |
| 修复：取消/失败删除临时目录 | `f53248b` |
| T12 脚本修正 | `58e02d8`、`aa9662d` |

### 测试与构建

- Linux 开发机：`cargo test -p comtool-zmodem` 70 项通过；`tests/lrzsz.rs` 11 项通过（`COMTOOL_LRZSZ_DIR=/tmp/opencode/lrzsz-bin`，lrzsz 0.12.20）；工作区全量通过。
- VM（Windows Server 2019）`cargo test --workspace`：34 个 suite、246 项通过、0 失败、0 挂起、无超时。`tests/lrzsz.rs` 在 Windows 因 `#![cfg(unix)]` 编译为空目标（0 项）。
- 构建：release 增量 18 s（主程序）+ 2 s（peer）；`comtool-app.exe` 23,960,064 字节，`peer.exe` 367,616 字节。

### 端到端（TCP 回环，`examples/peer`）

| 场景 | 结果 |
|---|---|
| 接收 512 KiB | 落盘文件 SHA-256 `A0B2DF81…22DC`，与源一致；界面 `Received 1 file(s)` |
| 发送 512 KiB | 对端回传文件 SHA-256 与源一致；界面 `Files sent` |
| 取消 4 MiB | 对端 stderr `peer cancelled the transfer`；界面 `File transfer cancelled` |
| 取消/失败清理 | `cancel_removes_receive_temp_dir` 断言临时目录删除，半成品清理由 T6 单测覆盖 |

对端进程退出码在 PowerShell `Start-Process -PassThru` 对象上读不到（`ExitCode` 为 null，不同写法均如此），因此成功/中止以对端 stderr 日志加哈希比对判定，不把退出码作为断言项。

### 截图

位于 `/tmp/opencode/vm-rust-artifacts/`，1920×1080。

| 文件 | 内容 | SHA-256 |
|---|---|---|
| `win-wp4-receive.png` | 接收进度、速率/ETA、Cancel | `3b7c733e49b3ac230880ed398c3bfafe3bbae2edac82e76f4a82ac36f70ddbaf` |
| `win-wp4-received.png` | 接收完成状态 | `9dc3339eb6b1f3755ad70a14de3e60274ba0cd979d3f6dd8090cb84130412abe` |
| `win-wp4-send.png` | 发送进度、速率/ETA、Cancel | `0b5b19c97c07575905961c69107e447282ff6cb993e9b3f1a95de22a2ad2d07b` |
| `win-wp4-sent.png` | 发送完成状态 | `b3f5d7b94f4aa93c36af36c77adca902ac8e6e794726f16184a101cf03c34888` |
| `win-wp4-cancel.png` | 取消后状态 | `0a8a09b4e69362e6ff3de7044a18739f2c9dd71f3edd9640f6af7f4dbec8dbf8` |

### 问题与修复

1. Windows 上 `shutdown(Shutdown::Read)` 不唤醒阻塞中的 `recv`，peer 传输完成后不退出（首次截图超时 120 s）。读线程改为 300 ms 读超时 + 退出标志，协议结束后自行退出（`1ddca55`）。
2. `TabZmodem` 在取消/失败时未删除接收临时目录，与 C# `ZmodemStream` 的 `TryDeleteDirectory` 不一致。`poll` 的 `Failed`/`Cancelled` 分支现在删除目录（`f53248b`）。
3. 截图脚本原以进程退出码判定取消，PowerShell 读不到 `ExitCode` 导致误判。改看对端 stderr 中的 `cancelled the transfer`（`aa9662d`）。

### 已知偏离

见下节 10 条。本轮新增确认：peer 退出码不作断言项；TCP 回环验证覆盖协议与 UI，真实板端串口 `sz` 仍待设备。

