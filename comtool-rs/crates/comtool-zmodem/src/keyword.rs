//! PTY 字节流关键字着色（移植 C# `MobaKeywordHighlighter`）。
//!
//! 远端程序自带 ANSI 前景/背景色优先：只有两者都处于默认态时才注入 SGR。
//! 转义序列原样透传，SGR 状态跨块跟踪；关键字可能跨块，尾部前缀暂存后再补发。

use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};

/// 尾部暂存上限（字符）。
pub const HOLD_LIMIT: usize = 24;
/// 无后续输入时补发暂存的延时（毫秒），由调用方计时。
pub const FLUSH_MS: u64 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Underline,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightMagenta,
    BrightCyan,
}

#[derive(Clone, Copy)]
struct Boundary {
    left_digits: bool,
    right_digits: bool,
}

struct Rule {
    re: Regex,
    color: Color,
    group: usize,
    boundary: Option<Boundary>,
    /// 布尔规则：需手工检查捕获组之后的字符（替代 .NET 正向断言）。
    boolean: bool,
}

fn rx(pattern: &str) -> Regex {
    // C# 八个规则全部使用 `RegexOptions.IgnoreCase`（`MobaKeywordHighlighter.cs`），
    // 大写/混合大小写的 ERROR、Failed、Permission denied 同样要着色。
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .expect("内置关键字正则必须可编译")
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        Rule {
            re: rx(r"(https?://[A-Za-z0-9_.&?=%~#{}()@+\-]+:?[A-Za-z0-9_./&?=%~#{}()@+\-]+)"),
            color: Color::Underline,
            group: 1,
            boundary: Some(Boundary {
                left_digits: false,
                right_digits: true,
            }),
            boolean: false,
        },
        Rule {
            re: rx(
                r"(?:(?:bad|wrong|incorrect|improper|invalid|unsupported)(?: file| memory)? (?:descriptor|alloc(?:ation)?|addr(?:ess)?|owner(?:ship)?|arg(?:ument)?|param(?:eter)?|setting|length|filename)|not properly|improperly|(?:operation |connection |authentication |access |permission )?(?:denied|disallowed|not allowed|refused|problem|failed|failure|not permitted)|no [A-Za-z]+(?: [A-Za-z]+)? found|invalid|unsupported|not supported|seg(?:mentation )?fault|corruption|corrupted|corrupt|overflow|underrun|not ok|unimplemented|unsuccessfull|not implemented|permerrors?|fehlers?|errore|errors?|erreurs?|fejl|virhe|greška|erro|fel|\(ee\)|\(ni\))",
            ),
            color: Color::BrightRed,
            group: 0,
            boundary: Some(Boundary {
                left_digits: false,
                right_digits: false,
            }),
            boolean: false,
        },
        Rule {
            re: rx(
                r"(?:accepted|allowed|enabled|connected|erfolgreich|exitoso|successo|sucedido|framgångsrik|successfully|successful|succeeded|success)",
            ),
            color: Color::BrightGreen,
            group: 0,
            boundary: Some(Boundary {
                left_digits: false,
                right_digits: false,
            }),
            boolean: false,
        },
        Rule {
            re: rx(
                r"(?:\[\-w[A-Za-z-]+\]|caught signal [0-9]+|cannot|(?:connection (?:to (?:remote host|[a-z0-9.]+) )?)?(?:closed|terminated|stopped|not responding)|exited|no more [A-Za-z] available|unexpected|(?:command |binary |file )?not found|ooo?o?o?ps|out of (?:space|memory)|low (?:memory|disk)|unknown|disabled|disconnected|deprecated|refused|disconnect(?:ion)?|advertencia|avvertimento|attention|warnings?|achtung|exclamation|alerts?|warnungs?|advarsel|pedwarn|aviso|varoitus|upozorenje|peringatan|uyari|varning|avertissement|\(ww\)|\(\?\?\)|could not|unable to)",
            ),
            color: Color::BrightYellow,
            group: 0,
            boundary: Some(Boundary {
                left_digits: false,
                right_digits: false,
            }),
            boolean: false,
        },
        Rule {
            re: rx(
                r"(?:localhost|(?:[1-9]|[1-9][0-9]|1[0-9][0-9]|2[0-4][0-9]|25[0-4])\.[0-9]+\.[0-9]+\.[0-9]+|null|none)",
            ),
            color: Color::BrightMagenta,
            group: 0,
            boundary: Some(Boundary {
                left_digits: true,
                right_digits: true,
            }),
            boolean: false,
        },
        Rule {
            re: rx(
                r"(?:last (?:failed )?login:|launching|checking|loading|creating|building|important|booting|starting|notice|informational|informationen|informazioni|informação|oplysninger|informations?|info|información|informasi|note|\(ii\)|\(!!\))",
            ),
            color: Color::BrightCyan,
            group: 0,
            boundary: Some(Boundary {
                left_digits: false,
                right_digits: false,
            }),
            boolean: false,
        },
        Rule {
            re: rx(r#"[=>"':.,;({\[]\s*(false|no|ko)"#),
            color: Color::BrightRed,
            group: 1,
            boundary: None,
            boolean: true,
        },
        Rule {
            re: rx(r#"[=>"':.,;({\[]\s*(true|yes|ok)"#),
            color: Color::BrightGreen,
            group: 1,
            boundary: None,
            boolean: true,
        },
    ]
});

static PHRASES: &[&str] = &[
    "last login:",
    "last failed login:",
    "launching",
    "checking",
    "loading",
    "creating",
    "building",
    "important",
    "booting",
    "starting",
    "notice",
    "informational",
    "information",
    "info",
    "note",
    "connected",
    "success",
    "successful",
    "successfully",
    "succeeded",
    "accepted",
    "allowed",
    "enabled",
    "error",
    "failed",
    "failure",
    "invalid",
    "unsupported",
    "not supported",
    "not found",
    "not ok",
    "not implemented",
    "not properly",
    "connection refused",
    "connection closed",
    "connection terminated",
    "connection stopped",
    "disconnected",
    "warning",
    "cannot",
    "could not",
    "unable to",
    "unknown",
    "out of memory",
    "out of space",
    "localhost",
    "http://",
    "https://",
];

const RED: &[u8] = b"\x1b[38;2;255;107;107m";
const GREEN: &[u8] = b"\x1b[38;2;126;231;135m";
const YELLOW: &[u8] = b"\x1b[38;2;255;255;102m";
const MAGENTA: &[u8] = b"\x1b[38;2;255;124;214m";
const CYAN: &[u8] = b"\x1b[38;2;102;224;255m";
const UNDERLINE: &[u8] = b"\x1b[4m";
const DEFAULT_FG: &[u8] = b"\x1b[39m";
const NO_UNDERLINE: &[u8] = b"\x1b[24m";

/// 字节流关键字着色器；`transform` 可跨块调用。
#[derive(Default)]
pub struct KeywordHighlighter {
    /// 不完整 UTF-8 序列的尾部字节。
    utf8_carry: Vec<u8>,
    /// 可能是关键字前缀的尾部文本。
    text_carry: String,
    /// 未完结的转义序列。
    escape_carry: Vec<u8>,
    foreground_default: bool,
    background_default: bool,
}

impl KeywordHighlighter {
    pub fn new() -> Self {
        Self {
            foreground_default: true,
            background_default: true,
            ..Self::default()
        }
    }

    /// 是否暂存了可能跨块的关键字前缀。
    pub fn has_pending(&self) -> bool {
        !self.text_carry.is_empty()
    }

    /// 转换一块 PTY 输出；返回注入 SGR 后的字节。
    pub fn transform(&mut self, data: &[u8]) -> Vec<u8> {
        if data.is_empty() {
            return Vec::new();
        }
        // 二进制串口流不是文本，注入转义序列有风险。
        if data.contains(&0) {
            return data.to_vec();
        }

        let mut input = std::mem::take(&mut self.escape_carry);
        input.extend_from_slice(data);

        let mut output = Vec::with_capacity(input.len() + 32);
        let mut text: Vec<u8> = Vec::new();
        let mut index = 0usize;
        while index < input.len() {
            if input[index] != 0x1b {
                text.push(input[index]);
                index += 1;
                continue;
            }

            self.flush_text(&mut text, &mut output, false);
            if index + 1 >= input.len() {
                self.escape_carry.push(input[index]);
                break;
            }

            if input[index + 1] == b'[' {
                let mut end = index + 2;
                while end < input.len() && !(0x40..=0x7e).contains(&input[end]) {
                    end += 1;
                }
                if end >= input.len() {
                    self.escape_carry.extend_from_slice(&input[index..]);
                    break;
                }
                let seq = &input[index..=end];
                output.extend_from_slice(seq);
                self.update_sgr(seq);
                index = end + 1;
                continue;
            }

            if input[index + 1] == b']' {
                let mut end = index + 2;
                let mut found = false;
                while end < input.len() {
                    if input[end] == 0x07 {
                        found = true;
                        break;
                    }
                    if input[end] == 0x1b && end + 1 < input.len() && input[end + 1] == b'\\' {
                        found = true;
                        end += 1;
                        break;
                    }
                    end += 1;
                }
                if !found {
                    self.escape_carry.extend_from_slice(&input[index..]);
                    break;
                }
                output.extend_from_slice(&input[index..=end]);
                index = end + 1;
                continue;
            }

            output.extend_from_slice(&input[index..index + 2]);
            index += 2;
        }

        self.flush_text(&mut text, &mut output, true);
        output
    }

    /// 补发上块暂存的关键字前缀（无后续输入时由调用方在 `FLUSH_MS` 后调用）。
    pub fn flush_pending(&mut self) -> Vec<u8> {
        if self.text_carry.is_empty() {
            return Vec::new();
        }
        let text = std::mem::take(&mut self.text_carry);
        let mut output = Vec::with_capacity(text.len() + 16);
        if !self.foreground_default || !self.background_default {
            output.extend_from_slice(text.as_bytes());
        } else {
            emit_highlighted(&text, &mut output);
        }
        output
    }

    fn flush_text(&mut self, bytes: &mut Vec<u8>, output: &mut Vec<u8>, allow_hold: bool) {
        if bytes.is_empty() && self.utf8_carry.is_empty() && self.text_carry.is_empty() {
            return;
        }

        let mut raw = std::mem::take(&mut self.utf8_carry);
        raw.append(bytes);

        let mut decoded = String::new();
        match std::str::from_utf8(&raw) {
            Ok(s) => {
                if s.contains('\u{FFFD}') {
                    // 合法字节里显式出现替换字符：同样按非 UTF-8 原样保留。
                    if !self.text_carry.is_empty() {
                        output.extend_from_slice(self.text_carry.as_bytes());
                        self.text_carry.clear();
                    }
                    output.extend_from_slice(&raw);
                    return;
                }
                decoded.push_str(s);
            }
            Err(e) => {
                let valid = e.valid_up_to();
                if e.error_len().is_some() {
                    // 非法 UTF-8（如 GBK 串口流）：保留原始字节，不做替换。
                    if !self.text_carry.is_empty() {
                        output.extend_from_slice(self.text_carry.as_bytes());
                        self.text_carry.clear();
                    }
                    output.extend_from_slice(&raw);
                    return;
                }
                decoded.push_str(std::str::from_utf8(&raw[..valid]).expect("valid prefix"));
                self.utf8_carry = raw[valid..].to_vec();
            }
        }

        let mut text = std::mem::take(&mut self.text_carry);
        text.push_str(&decoded);
        let hold = if allow_hold {
            find_hold_length(&text)
        } else {
            0
        };
        if hold > 0 {
            let cut = text.len()
                - text
                    .chars()
                    .rev()
                    .take(hold)
                    .map(char::len_utf8)
                    .sum::<usize>();
            self.text_carry = text[cut..].to_string();
            text.truncate(cut);
        }
        if text.is_empty() {
            return;
        }
        if !self.foreground_default || !self.background_default {
            output.extend_from_slice(text.as_bytes());
        } else {
            emit_highlighted(&text, output);
        }
    }

    fn update_sgr(&mut self, sequence: &[u8]) {
        if sequence.len() < 3 || sequence[sequence.len() - 1] != b'm' {
            return;
        }
        let body = std::str::from_utf8(&sequence[2..sequence.len() - 1]).unwrap_or("0");
        let body = if body.is_empty() { "0" } else { body };
        let parts: Vec<&str> = body.split(';').collect();
        let mut index = 0usize;
        while index < parts.len() {
            let part = parts[index];
            if part.contains(':') {
                if part.starts_with("38:") {
                    self.foreground_default = false;
                } else if part.starts_with("48:") {
                    self.background_default = false;
                }
                index += 1;
                continue;
            }
            if let Ok(value) = part.parse::<i32>() {
                match value {
                    0 => {
                        self.foreground_default = true;
                        self.background_default = true;
                    }
                    39 => self.foreground_default = true,
                    49 => self.background_default = true,
                    30..=37 | 90..=97 => self.foreground_default = false,
                    40..=47 | 100..=107 => self.background_default = false,
                    38 => {
                        self.foreground_default = false;
                        let extended = parts.get(index + 1) == Some(&"5");
                        index += if extended { 2 } else { 4 };
                    }
                    48 => {
                        self.background_default = false;
                        let extended = parts.get(index + 1) == Some(&"5");
                        index += if extended { 2 } else { 4 };
                    }
                    _ => {}
                }
            }
            index += 1;
        }
    }
}

fn find_hold_length(text: &str) -> usize {
    if text.is_empty() || text.ends_with(['\r', '\n']) {
        return 0;
    }
    if PHRASES.iter().any(|p| ends_with_ci(text, p)) {
        return 0;
    }
    let total = text.chars().count();
    let max = total.min(HOLD_LIMIT);
    for length in (1..=max).rev() {
        let tail: String = text.chars().skip(total - length).collect();
        let tail_len = tail.chars().count();
        if PHRASES
            .iter()
            .any(|p| tail_len < p.chars().count() && starts_with_ci(p, &tail))
        {
            return length;
        }
    }
    0
}

fn ends_with_ci(text: &str, phrase: &str) -> bool {
    let mut t = text.chars().rev();
    let mut p = phrase.chars().rev();
    let mut matched = 0usize;
    loop {
        match p.next() {
            None => return matched > 0 || phrase.is_empty(),
            Some(pc) => match t.next() {
                None => return false,
                Some(tc) => {
                    if !tc.eq_ignore_ascii_case(&pc) {
                        return false;
                    }
                    matched += 1;
                }
            },
        }
    }
}

fn starts_with_ci(phrase: &str, tail: &str) -> bool {
    let mut p = phrase.chars();
    for tc in tail.chars() {
        match p.next() {
            Some(pc) if tc.eq_ignore_ascii_case(&pc) => {}
            _ => return false,
        }
    }
    true
}

fn boundary_ok(text: &str, start: usize, end: usize, b: Boundary) -> bool {
    let prev = text[..start].chars().next_back();
    let next = text[end..].chars().next();
    let left_bad = |c: char| {
        c.is_ascii_alphabetic()
            || c == '_'
            || c == '&'
            || c == '-'
            || (b.left_digits && c.is_ascii_digit())
    };
    let right_bad = |c: char| {
        c.is_ascii_alphabetic() || c == '_' || c == '-' || (b.right_digits && c.is_ascii_digit())
    };
    !prev.is_some_and(left_bad) && !next.is_some_and(right_bad)
}

fn boolean_tail_ok(text: &str, end: usize) -> bool {
    let Some(next) = text[end..].chars().next() else {
        return true;
    };
    matches!(
        next,
        ']' | '=' | '>' | '"' | '\'' | ':' | '.' | ',' | ';' | ')' | '}' | ' ' | '\r' | '\n'
    )
}

fn emit_highlighted(text: &str, output: &mut Vec<u8>) {
    let chars: Vec<char> = text.chars().collect();
    let mut colors: Vec<Option<Color>> = vec![None; chars.len()];
    for rule in RULES.iter() {
        for caps in rule.re.captures_iter(text) {
            let Some(captured) = caps.get(rule.group) else {
                continue;
            };
            if let Some(boundary) = rule.boundary
                && !boundary_ok(text, captured.start(), captured.end(), boundary)
            {
                continue;
            }
            if rule.boolean && !boolean_tail_ok(text, captured.end()) {
                continue;
            }
            let start = text[..captured.start()].chars().count();
            let end = start + captured.as_str().chars().count();
            for slot in colors.iter_mut().take(end).skip(start) {
                if slot.is_none() {
                    *slot = Some(rule.color);
                }
            }
        }
    }

    if colors.iter().all(Option::is_none) {
        output.extend_from_slice(text.as_bytes());
        return;
    }

    let mut index = 0usize;
    while index < colors.len() {
        match colors[index] {
            None => {
                let start = index;
                while index < colors.len() && colors[index].is_none() {
                    index += 1;
                }
                output.extend_from_slice(text_from_chars(&chars[start..index]).as_bytes());
            }
            Some(color) => {
                let end = {
                    let mut e = index;
                    while e < colors.len() && colors[e] == Some(color) {
                        e += 1;
                    }
                    e
                };
                output.extend_from_slice(match color {
                    Color::Underline => UNDERLINE,
                    Color::BrightRed => RED,
                    Color::BrightGreen => GREEN,
                    Color::BrightYellow => YELLOW,
                    Color::BrightMagenta => MAGENTA,
                    Color::BrightCyan => CYAN,
                });
                output.extend_from_slice(text_from_chars(&chars[index..end]).as_bytes());
                output.extend_from_slice(if color == Color::Underline {
                    NO_UNDERLINE
                } else {
                    DEFAULT_FG
                });
                index = end;
            }
        }
    }
}

fn text_from_chars(chars: &[char]) -> String {
    chars.iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_constant_is_ascii() {
        assert_eq!(RED, b"\x1b[38;2;255;107;107m");
    }
}
