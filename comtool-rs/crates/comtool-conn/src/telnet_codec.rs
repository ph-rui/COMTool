//! Telnet IAC 协商状态机与出口转义（逐字节对齐 C# `TelnetStream`）。
//!
//! 状态跨 `feed` 调用保留：协商序列可能被 TCP 分片切开。

pub const IAC: u8 = 255;
pub const SE: u8 = 240;
pub const SB: u8 = 250;
pub const WILL: u8 = 251;
pub const WONT: u8 = 252;
pub const DO: u8 = 253;
pub const DONT: u8 = 254;

pub const OPT_BINARY: u8 = 0;
pub const OPT_ECHO: u8 = 1;
pub const OPT_SGA: u8 = 3;
pub const OPT_TTYPE: u8 = 24;
pub const OPT_NAWS: u8 = 31;

const TTYPE_IS: u8 = 0;
const TTYPE_SEND: u8 = 1;

const DEFAULT_TERMINAL_TYPE: &str = "XTERM-256COLOR";
const DEFAULT_COLUMNS: u16 = 100;
const DEFAULT_ROWS: u16 = 30;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    /// 去掉 IAC 序列后的终端数据。
    pub data: Vec<u8>,
    /// 本次需要回写的协商字节（未编码，直接写给 socket）。
    pub replies: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ParseState {
    #[default]
    Data,
    Iac,
    Negotiation,
    Subnegotiation,
    SubnegotiationIac,
}

pub struct TelnetCodec {
    terminal_type: String,
    columns: u16,
    rows: u16,
    state: ParseState,
    verb: u8,
    started: bool,
    skip_leading_lf: bool,
    subnegotiation: Vec<u8>,
    local_ttype: bool,
    local_naws: bool,
    local_sga: bool,
    local_binary: bool,
    remote_echo: bool,
    remote_sga: bool,
    remote_binary: bool,
}

impl TelnetCodec {
    pub fn new(terminal_type: &str, columns: u16, rows: u16) -> Self {
        Self {
            terminal_type: if terminal_type.trim().is_empty() {
                DEFAULT_TERMINAL_TYPE.to_string()
            } else {
                terminal_type.to_string()
            },
            columns: if columns == 0 {
                DEFAULT_COLUMNS
            } else {
                columns
            },
            rows: if rows == 0 { DEFAULT_ROWS } else { rows },
            state: ParseState::Data,
            verb: 0,
            started: false,
            skip_leading_lf: false,
            subnegotiation: Vec::new(),
            local_ttype: false,
            local_naws: false,
            local_sga: false,
            local_binary: false,
            remote_echo: false,
            remote_sga: false,
            remote_binary: false,
        }
    }

    /// 启动握手 12 字节；只发一次（C# `Start`）。
    pub fn start(&mut self) -> Vec<u8> {
        if self.started {
            return Vec::new();
        }
        self.started = true;
        vec![
            IAC, WILL, OPT_TTYPE, IAC, WILL, OPT_NAWS, IAC, WILL, OPT_SGA, IAC, DO, OPT_SGA,
        ]
    }

    pub fn terminal_type(&self) -> &str {
        &self.terminal_type
    }

    /// 解码一批入站字节，并生成协商回复。解析状态跨调用保留。
    pub fn feed(&mut self, input: &[u8]) -> Decoded {
        let mut out = Decoded::default();
        for &value in input {
            match self.state {
                ParseState::Data => {
                    if value == IAC {
                        self.state = ParseState::Iac;
                    } else {
                        out.data.push(value);
                    }
                }
                ParseState::Iac => {
                    if value == IAC {
                        out.data.push(IAC);
                        self.state = ParseState::Data;
                    } else if matches!(value, WILL | WONT | DO | DONT) {
                        self.verb = value;
                        self.state = ParseState::Negotiation;
                    } else if value == SB {
                        self.subnegotiation.clear();
                        self.state = ParseState::Subnegotiation;
                    } else {
                        // NOP / GA 等两字节命令：无终端数据。
                        self.state = ParseState::Data;
                    }
                }
                ParseState::Negotiation => {
                    self.handle_negotiation(self.verb, value, &mut out.replies);
                    self.state = ParseState::Data;
                }
                ParseState::Subnegotiation => {
                    if value == IAC {
                        self.state = ParseState::SubnegotiationIac;
                    } else {
                        self.subnegotiation.push(value);
                    }
                }
                ParseState::SubnegotiationIac => {
                    if value == SE {
                        self.handle_subnegotiation(&mut out.replies);
                        self.state = ParseState::Data;
                    } else if value == IAC {
                        self.subnegotiation.push(IAC);
                        self.state = ParseState::Subnegotiation;
                    } else {
                        // 非法终止：丢弃整个子协商并消费该字节。
                        self.subnegotiation.clear();
                        self.state = ParseState::Data;
                    }
                }
            }
        }
        out
    }

    /// 出口转义：IAC 双写、CR→CRLF、吞掉 CR 后紧跟的 LF；二进制模式下原样。
    pub fn encode(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() + 8);
        for &value in data {
            if value == IAC {
                out.push(IAC);
                out.push(IAC);
                self.skip_leading_lf = false;
                continue;
            }
            if self.local_binary {
                out.push(value);
                self.skip_leading_lf = false;
                continue;
            }
            if value == b'\r' {
                out.push(b'\r');
                out.push(b'\n');
                self.skip_leading_lf = true;
            } else if value == b'\n' {
                if self.skip_leading_lf {
                    self.skip_leading_lf = false;
                } else {
                    out.push(b'\r');
                    out.push(b'\n');
                }
            } else {
                out.push(value);
                self.skip_leading_lf = false;
            }
        }
        out
    }

    /// 窗口变化：任一为 0 → 忽略；未协商 NAWS → 只更新存储值。
    pub fn resize(&mut self, columns: u16, rows: u16) -> Vec<u8> {
        if columns == 0 || rows == 0 {
            return Vec::new();
        }
        self.columns = columns;
        self.rows = rows;
        if !self.local_naws {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.send_naws(&mut out);
        out
    }

    fn handle_negotiation(&mut self, verb: u8, option: u8, replies: &mut Vec<u8>) {
        match verb {
            WILL => match option {
                OPT_ECHO => {
                    if !self.remote_echo {
                        self.remote_echo = true;
                        send_command(replies, DO, option);
                    }
                }
                OPT_SGA => {
                    if !self.remote_sga {
                        self.remote_sga = true;
                        send_command(replies, DO, option);
                    }
                }
                OPT_BINARY => {
                    if !self.remote_binary {
                        self.remote_binary = true;
                        send_command(replies, DO, option);
                    }
                }
                _ => send_command(replies, DONT, option),
            },
            DO => match option {
                OPT_TTYPE => {
                    if !self.local_ttype {
                        self.local_ttype = true;
                        send_command(replies, WILL, option);
                    }
                }
                OPT_NAWS => {
                    if !self.local_naws {
                        self.local_naws = true;
                        send_command(replies, WILL, option);
                    }
                    // C# else 分支同样发 NAWS：每次都发。
                    self.send_naws(replies);
                }
                OPT_SGA => {
                    if !self.local_sga {
                        self.local_sga = true;
                        send_command(replies, WILL, option);
                    }
                }
                OPT_BINARY => {
                    if !self.local_binary {
                        self.local_binary = true;
                        send_command(replies, WILL, option);
                    }
                }
                _ => send_command(replies, WONT, option),
            },
            WONT => match option {
                OPT_ECHO => self.remote_echo = false,
                OPT_SGA => self.remote_sga = false,
                OPT_BINARY => self.remote_binary = false,
                _ => {}
            },
            DONT => match option {
                OPT_TTYPE => self.local_ttype = false,
                OPT_NAWS => self.local_naws = false,
                OPT_SGA => self.local_sga = false,
                OPT_BINARY => self.local_binary = false,
                _ => {}
            },
            _ => {}
        }
    }

    fn handle_subnegotiation(&mut self, replies: &mut Vec<u8>) {
        if self.subnegotiation.len() >= 2
            && self.subnegotiation[0] == OPT_TTYPE
            && self.subnegotiation[1] == TTYPE_SEND
        {
            let mut payload = vec![OPT_TTYPE, TTYPE_IS];
            payload.extend_from_slice(self.terminal_type.as_bytes());
            send_subnegotiation(replies, &payload);
        }
    }

    fn send_naws(&self, replies: &mut Vec<u8>) {
        let columns = self.columns.clamp(1, u16::MAX);
        let rows = self.rows.clamp(1, u16::MAX);
        send_subnegotiation(
            replies,
            &[
                OPT_NAWS,
                (columns >> 8) as u8,
                columns as u8,
                (rows >> 8) as u8,
                rows as u8,
            ],
        );
    }
}

fn send_command(out: &mut Vec<u8>, verb: u8, option: u8) {
    out.extend_from_slice(&[IAC, verb, option]);
}

fn send_subnegotiation(out: &mut Vec<u8>, payload: &[u8]) {
    out.extend_from_slice(&[IAC, SB]);
    for &value in payload {
        out.push(value);
        if value == IAC {
            out.push(IAC);
        }
    }
    out.extend_from_slice(&[IAC, SE]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codec() -> TelnetCodec {
        TelnetCodec::new("XTERM-256COLOR", 80, 30)
    }

    #[test]
    fn start_bytes_exact() {
        let mut c = codec();
        assert_eq!(
            c.start(),
            [
                0xFF, 0xFB, 0x18, 0xFF, 0xFB, 0x1F, 0xFF, 0xFB, 0x03, 0xFF, 0xFD, 0x03
            ]
        );
        assert_eq!(c.start(), Vec::<u8>::new());
    }

    #[test]
    fn iac_iac_yields_ff() {
        let d = codec().feed(&[0x41, 0xFF, 0xFF, 0x42]);
        assert_eq!(d.data, b"A\xFFB");
        assert!(d.replies.is_empty());
    }

    #[test]
    fn unknown_will_dont_and_unknown_do_wont() {
        let d = codec().feed(&[0xFF, 0xFB, 0x63]);
        assert_eq!(d.replies, [0xFF, 0xFE, 0x63]);
        let d = codec().feed(&[0xFF, 0xFD, 0x63]);
        assert_eq!(d.replies, [0xFF, 0xFC, 0x63]);
    }

    #[test]
    fn will_echo_replied_once() {
        let mut c = codec();
        assert_eq!(c.feed(&[0xFF, 0xFB, 0x01]).replies, [0xFF, 0xFD, 0x01]);
        assert!(c.feed(&[0xFF, 0xFB, 0x01]).replies.is_empty());
        // WONT 清标志后可再次回
        assert!(c.feed(&[0xFF, 0xFC, 0x01]).replies.is_empty());
        assert_eq!(c.feed(&[0xFF, 0xFB, 0x01]).replies, [0xFF, 0xFD, 0x01]);
    }

    #[test]
    fn do_naws_sends_will_then_naws() {
        let d = codec().feed(&[0xFF, 0xFD, 31]);
        assert_eq!(
            d.replies,
            [
                0xFF, 0xFB, 0x1F, 0xFF, 0xFA, 0x1F, 0x00, 0x50, 0x00, 0x1E, 0xFF, 0xF0
            ]
        );
    }

    #[test]
    fn naws_255_is_escaped() {
        let mut c = TelnetCodec::new("XTERM-256COLOR", 255, 30);
        let d = c.feed(&[0xFF, 0xFD, 31]);
        assert_eq!(
            d.replies,
            [
                0xFF, 0xFB, 0x1F, 0xFF, 0xFA, 0x1F, 0x00, 0xFF, 0xFF, 0x00, 0x1E, 0xFF, 0xF0
            ]
        );
    }

    #[test]
    fn ttype_send_returns_is_payload() {
        let mut c = codec();
        let d = c.feed(&[0xFF, 0xFA, 0x18, 0x01, 0xFF, 0xF0]);
        let mut expected = vec![0xFF, 0xFA, 0x18, 0x00];
        expected.extend_from_slice(b"XTERM-256COLOR");
        expected.extend_from_slice(&[0xFF, 0xF0]);
        assert_eq!(d.replies, expected);
        assert!(d.data.is_empty());
    }

    #[test]
    fn split_sequences_across_feeds() {
        let mut a = codec();
        let mut b = codec();
        a.feed(&[0xFF]);
        let d1 = a.feed(&[0xFB, 0x18]);
        let d2 = b.feed(&[0xFF, 0xFB, 0x18]);
        assert_eq!(d1.replies, d2.replies);
        assert_eq!(d1.data, d2.data);
    }

    #[test]
    fn sb_invalid_terminator_drops_whole() {
        let d = codec().feed(&[0xFF, 0xFA, 0x18, 0x01, 0xFF, 0x99]);
        assert!(d.data.is_empty());
        assert!(d.replies.is_empty());
        // 非法终止后回到 Data：后续普通字节按数据输出（C# 同）。
        let d = codec().feed(&[0xFF, 0xFA, 0x18, 0x01, 0xFF, 0x99, 0x41]);
        assert_eq!(d.data, b"A");
        assert!(d.replies.is_empty());
    }

    #[test]
    fn egress_crlf_and_skip_lf_across_calls() {
        let mut c = codec();
        assert_eq!(c.encode(b"x\r"), b"x\r\n");
        assert_eq!(c.encode(b"\n"), Vec::<u8>::new());
        assert_eq!(c.encode(b"\n"), b"\r\n");
    }

    #[test]
    fn egress_iac_doubled_even_before_binary() {
        let mut c = codec();
        assert_eq!(c.encode(&[0xFF]), [0xFF, 0xFF]);
    }

    #[test]
    fn binary_mode_disables_crlf_translation() {
        let mut c = codec();
        c.feed(&[0xFF, 0xFD, 0x00]); // DO BINARY
        assert_eq!(c.encode(b"\r"), [0x0D]);
        assert_eq!(c.encode(b"\n"), [0x0A]);
        assert_eq!(c.encode(&[0xFF]), [0xFF, 0xFF], "IAC 仍双写");
    }

    #[test]
    fn resize_before_naws_is_silent_then_sends() {
        let mut c = TelnetCodec::new("T", 80, 24);
        assert_eq!(c.resize(100, 40), Vec::<u8>::new(), "未协商 NAWS");
        assert!(!c.feed(&[0xFF, 0xFD, 31]).replies.is_empty());
        assert_eq!(
            c.resize(100, 40),
            [0xFF, 0xFA, 0x1F, 0x00, 0x64, 0x00, 0x28, 0xFF, 0xF0]
        );
        assert_eq!(c.resize(0, 40), Vec::<u8>::new(), "0 忽略且不更新");
        assert_eq!(
            c.resize(120, 50),
            [0xFF, 0xFA, 0x1F, 0x00, 0x78, 0x00, 0x32, 0xFF, 0xF0]
        );
    }
}
