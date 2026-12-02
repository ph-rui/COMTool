//! 六套语法高亮方案与规则引擎（对齐 C# `SyntaxHighlightRules`）。
//!
//! 规则按声明顺序抢占字符区间，先到先得，段与段不重叠；返回的区间为字符
//! 偏移（与 C# `string.Length` / 字符索引一致），不是字节偏移。

use std::sync::OnceLock;

/// 调色板：红、绿、黄、蓝、品红、青（MobaXterm RGB）。
pub const PALETTE: [u32; 6] = [
    0xff6060, 0x60ff60, 0xffff36, 0x6060ff, 0xff4dff, 0x36ffff,
];

/// 高亮方案；`PerLine` 仅为 config.json 兼容保留，无规则。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightScheme {
    Default,
    ErrorWarning,
    UnixShell,
    Cisco,
    PerLine,
    Sql,
    Standard,
}

impl HighlightScheme {
    /// config.json `terminal.syntaxHighlight` 键名 → 方案（未知值回落 `Default`）。
    pub fn from_name(key: &str) -> Self {
        match key.trim().to_lowercase().as_str() {
            "error_warning" | "ews" => Self::ErrorWarning,
            "unix_shell" | "unix" => Self::UnixShell,
            "cisco" => Self::Cisco,
            "per_line" | "perline" => Self::PerLine,
            "sql" => Self::Sql,
            "standard" | "standard_keywords" => Self::Standard,
            _ => Self::Default,
        }
    }

    /// 方案 → config.json 键名。
    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::ErrorWarning => "error_warning",
            Self::UnixShell => "unix_shell",
            Self::Cisco => "cisco",
            Self::PerLine => "per_line",
            Self::Sql => "sql",
            Self::Standard => "standard",
        }
    }

    /// `☰ → 语法高亮` 子菜单顺序（不含 `PerLine`）。
    pub const MENU: [Self; 6] = [
        Self::Default,
        Self::ErrorWarning,
        Self::UnixShell,
        Self::Cisco,
        Self::Sql,
        Self::Standard,
    ];
}

/// 一个高亮段：行内字符区间 `[start, end)` 与 `0xRRGGBB` 颜色。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub color: u32,
}

#[derive(Clone)]
struct Rule {
    re: regex::Regex,
    color: u32,
    /// 需要 `[0-9A-Za-z_&-]` / `[0-9A-Za-z_-]` 边界检查（替代 .NET 前后负向断言）。
    guarded: bool,
}

impl Rule {
    fn new(pattern: &str, color: u32) -> Self {
        Self {
            re: regex::RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .expect("内置高亮正则必须可编译"),
            color: PALETTE[color as usize - 1],
            guarded: false,
        }
    }

    fn guarded(pattern: &str, color: u32) -> Self {
        Self {
            guarded: true,
            ..Self::new(pattern, color)
        }
    }
}

fn ews_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            // 短语必须先于单词，抢占机制下否则只剩半句。
            Rule::new(r"\b(operation|connection|authentication|access|permission|file|memory) (denied|disallowed|not allowed|refused|problem|failure|corrupt(ed|ion)?)\b", 1),
            Rule::new(r"\bno [a-z]+( [a-z]+)? found\b", 1),
            Rule::new(r"\bbad (file |memory )?(descriptor|allocation|address|owner(ship)?|argument|parameter|setting|length|filename)\b", 1),
            Rule::new(r"\b(error|errors|errore|fehler|fel|fejl|fatal|crash(ed|es)?|crashing|seg ?fault|corrupt|corrupted|corruption|denied|refused|failed|failure|failures|invalid|unsupported|not supported|not allowed|disallowed|not permitted|overflow|underflow|not implemented|unimplemented|not ok|abort(ing|ed)?|critical)\b", 1),
            Rule::new(r"\b(warn|warning|warnings|warned|caution|attention|advice|unknown|unexpected|deprecat(ed|ion|es)?|could not|unable to|cannot|out of (space|memory|disk)|low (memory|disk|space)|no [a-z]+ available|disconnected|disconnect|not responding|closed|terminated|stopped|exited|oops|not found|missing)\b", 3),
            Rule::new(r"\bcaught signal \d+\b", 3),
            Rule::new(r"\b(success|successful|successfully|succeeded|succeed|ok|okay|yes|true|enabled|connected|accept(ed|ing)?|allow(ed|ing)?|complet(ed|ion))\b", 2),
            Rule::new(r"\blocalhost\b", 5),
            // IPv4：首段 1..254，netmask 255.x.x.x 不染。
            Rule::guarded(r"(?:[1-9]|[1-9][0-9]|1[0-9][0-9]|2[0-4][0-9]|25[0-4])\.[0-9]+\.[0-9]+\.[0-9]+", 5),
            Rule::guarded(r"(?:[0-9a-f]{2}(?::|-)){5}[0-9a-f]{2}", 5),
            Rule::new(r"\b(info|information|informational|notice|launching|checking|loading|creating|building|booting|starting|started|important|debug|last (failed )?login)\b", 6),
        ]
    })
}

fn unix_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule::new(r"^\s*#.*$", 2),
            Rule::new(r"\$\([^()]*\)|`[^`]+`", 1),
            Rule::new(r"\$\{[^}]*\}|\$[A-Za-z_][A-Za-z0-9_]*", 3),
            Rule::new(r"\b(if|then|else|elif|fi|for|in|do|done|case|esac|function|return|exit|break|continue|while|until|select|coproc)\b", 5),
            Rule::new(r"\b(echo|printf|export|set|unset|alias|unalias|source|cd|pwd|read|wait|trap|shift|local|readonly|declare|shopt|eval|exec|test|kill|ls|cat|grep|head|tail|type)\b", 6),
        ]
    })
}

fn cisco_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule::new(r"^\s*!.*$", 4),
            Rule::new(r"^\s*no\b", 1),
            Rule::new(r"\b(shutdown|down|disabled|unknown|fault|error|failed|denied|refused|problem|failure|not permitted|not allowed|disallowed|notconnect)\b", 1),
            Rule::new(r"^\s*(description|hostname|version|system).*$", 2),
            Rule::new(r"\b(enabled|connected|up|yes|ok)\b", 2),
            Rule::new(r"\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b", 3),
            Rule::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b", 3),
            Rule::new(r"\bvlan\s*\d+\b", 3),
            Rule::new(r"\b(\w+thernet|ge|fa|gi|te|se)\d+(?:/\d+)*\b", 3),
            Rule::new(r"\blocalhost\b", 3),
            Rule::new(r"\b(policy-map|class-map|class|global|logging|interface|failover|static|security-level|service-policy|spanning-tree|switchport|access-list|access-group)\b", 5),
            Rule::new(r"\b(link-updown|vlan(-range)?|route|port-forward|mtu|show|encapsulation|rate-limit|speed|duplex|autoneg|snmp-server|media-type|ip address|ip|monitor(session)?|ping|traceroute)\b", 6),
        ]
    })
}

fn sql_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule::new(r"\b(error|warning|cancel|cancelled|disable|drop|abort|after|asc|attach|before|begin|cascade|cluster|conflict|copy|cross|database|deferred|delimiters|desc|detach|each|end|explain|fail|for|full|ignore|immediate|initially|inner|instead|key|left|match|natural|of|offset|outer|pragma|raise|replace|restrict|right|row|statement|temp|temporary|trigger|vacuum|view)\b", 1),
            Rule::new(r"\b(enable|mysql|postgresql|postgre|oracle|server|db|ok|successful|success)\b", 2),
            Rule::new(r"\b(mode insert|lock|unlock|databases|dump|echo|exit|header|help|indices|mode|nullvalue|output|prompt|quit|read|separator|show|schema|tables|timeout|width|default|notnull|null|auto_increment)\b", 3),
            Rule::new(r"\b(charset|engine|table|dumping|dropping|_rowid_|main|oid|rowid|sqlite_master|sqlite_temp_master)\b", 5),
            Rule::new(r"\b(if exists|inner join|alter|all|and|as|between|by|case|collate|commit|constraint|create|deferrable|delete|distinct|else|except|foreign|from|glob|group|having|check|in|index|insert|intersect|into|is|isnull|join|like|limit|on|or|order|primary|references|rollback|select|set|then|transaction|union|unique|update|using|values|when|where)\b", 6),
        ]
    })
}

fn standard_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut rules = ews_rules().to_vec();
        rules.extend([
            Rule::new(r"\b\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?\b", 3),
            Rule::new(r"\b\d{4}-\d{2}-\d{2}\b", 3),
            Rule::new(r"\b\d{2}:\d{2}:\d{2}(?:[.,]\d+)?\b", 3),
            Rule::new(r"\[\s*\d+(?:\.\d+)?\s*\]", 3),
            Rule::guarded(r"(?:null|none)", 5),
        ]);
        rules
    })
}

fn rules_for(scheme: HighlightScheme) -> &'static [Rule] {
    match scheme {
        HighlightScheme::Standard => standard_rules(),
        HighlightScheme::ErrorWarning => ews_rules(),
        HighlightScheme::UnixShell => unix_rules(),
        HighlightScheme::Cisco => cisco_rules(),
        HighlightScheme::Sql => sql_rules(),
        HighlightScheme::Default | HighlightScheme::PerLine => &[],
    }
}

/// 前一个字符是否允许作为高亮段的起点边界（排除 `[0-9A-Za-z_&-]`）。
fn left_boundary_ok(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '&' || c == '-'),
    }
}

/// 后一个字符是否允许作为高亮段的终点边界（排除 `[0-9A-Za-z_-]`）。
fn right_boundary_ok(next: Option<char>) -> bool {
    match next {
        None => true,
        Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '-'),
    }
}

/// 在单行文本中查找高亮段；按规则顺序抢占，段与段不重叠。
pub fn find_spans(text: &str, scheme: HighlightScheme) -> Vec<HighlightSpan> {
    let rules = rules_for(scheme);
    if text.is_empty() || rules.is_empty() {
        return Vec::new();
    }

    let mut result = Vec::new();
    let mut claimed = vec![false; text.chars().count()];

    for rule in rules {
        for m in rule.re.find_iter(text) {
            if m.start() == m.end() {
                continue;
            }
            if rule.guarded {
                let prev = text[..m.start()].chars().next_back();
                let next = text[m.end()..].chars().next();
                if !left_boundary_ok(prev) || !right_boundary_ok(next) {
                    continue;
                }
            }

            let start = text[..m.start()].chars().count();
            let end = start + m.as_str().chars().count();
            if claimed[start..end].iter().any(|&c| c) {
                continue;
            }
            claimed[start..end].fill(true);
            result.push(HighlightSpan {
                start,
                end,
                color: rule.color,
            });
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_and_menu_order() {
        assert_eq!(
            HighlightScheme::from_name("ews"),
            HighlightScheme::ErrorWarning
        );
        assert_eq!(
            HighlightScheme::from_name("UNIX"),
            HighlightScheme::UnixShell
        );
        assert_eq!(
            HighlightScheme::from_name(" standard_keywords "),
            HighlightScheme::Standard
        );
        assert_eq!(
            HighlightScheme::from_name("per_line"),
            HighlightScheme::PerLine
        );
        assert_eq!(HighlightScheme::from_name("bogus"), HighlightScheme::Default);
        assert_eq!(
            HighlightScheme::MENU.map(HighlightScheme::key),
            [
                "default",
                "error_warning",
                "unix_shell",
                "cisco",
                "sql",
                "standard"
            ]
        );
    }

    #[test]
    fn phrase_beats_word_and_spans_do_not_overlap() {
        let spans = find_spans("permission denied for user", HighlightScheme::ErrorWarning);
        assert_eq!(spans.len(), 1, "短语整体一条: {spans:?}");
        assert_eq!((spans[0].start, spans[0].end), (0, 17));
        assert_eq!(spans[0].color, 0xff6060);
    }

    #[test]
    fn unix_comment_colors_whole_line() {
        let spans = find_spans("# echo $HOME", HighlightScheme::UnixShell);
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start, spans[0].end), (0, 12));
        assert_eq!(spans[0].color, 0x60ff60);
    }

    #[test]
    fn ipv4_and_mac_boundaries_match_csharp() {
        let spans = find_spans(
            "inet 192.168.1.10 netmask 255.255.255.0 ether 82:37:a3:fe:87:0b",
            HighlightScheme::ErrorWarning,
        );
        let texts: Vec<&str> = spans
            .iter()
            .map(|s| {
                &"inet 192.168.1.10 netmask 255.255.255.0 ether 82:37:a3:fe:87:0b"
                    [s.start..s.end]
            })
            .collect();
        assert!(texts.contains(&"192.168.1.10"), "{texts:?}");
        assert!(texts.contains(&"82:37:a3:fe:87:0b"), "{texts:?}");
        assert!(
            !texts.contains(&"255.255.255.0"),
            "netmask 不应命中: {texts:?}"
        );
    }

    #[test]
    fn standard_timestamp_and_null() {
        let line = "[ 67705.015] value = none";
        let spans = find_spans(line, HighlightScheme::Standard);
        assert!(spans.iter().any(|s| s.color == 0xffff36));
        assert!(spans.iter().any(|s| s.color == 0xff4dff));
    }

    #[test]
    fn default_and_per_line_have_no_rules() {
        assert!(find_spans("error http://x", HighlightScheme::Default).is_empty());
        assert!(find_spans("error http://x", HighlightScheme::PerLine).is_empty());
    }
}
