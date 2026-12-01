//! Telnet 提示符自动登录（对齐 C# `TelnetAutoLogin`）。
//!
//! 只在提示符**结尾**匹配用户名/密码，且各发一次；无提示符不发凭据。

use std::sync::LazyLock;

use regex::Regex;

const MAX_TAIL_CHARS: usize = 8192;

static ANSI_ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1B(?:\[[0-?]*[ -/]*[@-~]|\][^\x07]*(?:\x07|\x1B\\)|[@-Z\\-_])").unwrap()
});

static USER_PROMPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[\r\n])[^\r\n:]{0,80}?(?:>>?\s*)?(?:(?:please|enter|input|your)\s+)*(?:login(?:\s+as)?|login\s+(?:name|id)|user(?:\s*(?:name|id))?|account(?:\s*name)?|用户名|账号|登录名|登录|用户)\s*[:：][\s\x00]*\z",
    )
    .unwrap()
});

static PASSWORD_PROMPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[\r\n])[^\r\n:]{0,80}?(?:>>?\s*)?(?:(?:please|enter|input|your)\s+)*(?:password|passwd|passphrase|passcode|pin|密码|口令)(?:\s+for\s+[^\r\n:]+)?\s*[:：][\s\x00]*\z",
    )
    .unwrap()
});

pub struct TelnetAutoLogin {
    user: String,
    password: String,
    tail: String,
    user_sent: bool,
    password_sent: bool,
}

impl TelnetAutoLogin {
    /// `user`/`password` 为空保持空串（空用户名时 `observe` 永远不发）。
    pub fn new(user: &str, password: &str) -> Self {
        Self {
            user: user.to_string(),
            password: password.to_string(),
            tail: String::new(),
            user_sent: false,
            password_sent: false,
        }
    }

    /// 观察**已解码**的 Telnet 数据，返回需要发送的凭据行（每条以 `\r` 结尾）。
    pub fn observe(&mut self, data: &[u8]) -> Vec<String> {
        if self.user.is_empty() || data.is_empty() {
            return Vec::new();
        }

        // 与 C# 一致：每 chunk 独立有损解码，再追加到有界尾部缓冲。
        self.tail.push_str(&String::from_utf8_lossy(data));
        let count = self.tail.chars().count();
        if count > MAX_TAIL_CHARS {
            self.tail = self.tail.chars().skip(count - MAX_TAIL_CHARS).collect();
        }

        let text = ANSI_ESCAPE.replace_all(&self.tail, "");
        if !self.user_sent && USER_PROMPT.is_match(&text) {
            self.user_sent = true;
            self.tail.clear();
            return vec![format!("{}\r", self.user)];
        }
        if self.user_sent
            && !self.password_sent
            && !self.password.is_empty()
            && PASSWORD_PROMPT.is_match(&text)
        {
            self.password_sent = true;
            self.tail.clear();
            return vec![format!("{}\r", self.password)];
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_prompt_variants() {
        for p in [
            "User name:",
            "host login: ",
            ">>User Name: ",
            "Login name: ",
            "Login ID: ",
            "Account name: ",
            "Please enter your user name: ",
            "用户名：",
            "Login ID: \0",
        ] {
            let mut a = TelnetAutoLogin::new("root", "pw");
            assert_eq!(
                a.observe(p.as_bytes()),
                vec!["root\r".to_string()],
                "prompt={p:?}"
            );
            assert!(a.observe(p.as_bytes()).is_empty(), "只发一次");
        }
    }

    #[test]
    fn password_only_after_user_prompt() {
        let mut a = TelnetAutoLogin::new("root", "pw");
        assert!(a.observe(b"Password: ").is_empty(), "用户提示前不发密码");
        // C# 的提示符必须在行首：先前残留的 "Password: " 需换行后才可匹配。
        assert_eq!(a.observe(b"\r\nlogin: "), vec!["root\r".to_string()]);
        assert_eq!(a.observe(b"Password for admin: "), vec!["pw\r".to_string()]);
        assert!(a.observe(b"Password: ").is_empty());
    }

    #[test]
    fn ansi_is_stripped_and_prompt_must_end_text() {
        let mut a = TelnetAutoLogin::new("root", "pw");
        assert_eq!(
            a.observe(b"\x1b[1mlogin:\x1b[0m "),
            vec!["root\r".to_string()]
        );
        let mut b = TelnetAutoLogin::new("root", "pw");
        assert!(b.observe(b"login: extra text").is_empty());
    }

    #[test]
    fn empty_password_and_empty_user_never_send() {
        assert!(
            TelnetAutoLogin::new("root", "")
                .observe(b"Password: ")
                .is_empty()
        );
        assert!(
            TelnetAutoLogin::new("", "pw")
                .observe(b"login: ")
                .is_empty()
        );
    }

    #[test]
    fn utf8_split_between_chunks_is_lossy_not_panic() {
        let mut a = TelnetAutoLogin::new("root", "pw");
        a.observe(&[0xE7, 0x94]);
        a.observe(&[0xA8]);
        a.observe(b"\xe6\x88\xb7: ");
        // 不要求匹配（C# 同样会失败），只要求不 panic。
    }
}
