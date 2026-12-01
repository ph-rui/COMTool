//! 非 Windows 平台的 Zmodem 发送文件选择弹窗。
//!
//! Windows 走 `rfd` 原生对话框；其他平台没有可用的原生多选文件框，
//! 由本模块保存一段「每行一个路径」的文本，交给 `zmodem_tab::parse_send_paths`
//! 过滤。这里只放状态与解析逻辑，绘制在 `app.rs`，便于单测。

use std::path::PathBuf;

#[derive(Debug, Default, Clone)]
pub struct ZmodemSendDialog {
    pub open: bool,
    /// 目标 `Tab::id`；tab 可能已被关闭，确认前需按 id 再查一次。
    pub target: Option<u64>,
    pub text: String,
}

impl ZmodemSendDialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_for(&mut self, target: u64) {
        self.open = true;
        self.target = Some(target);
        self.text.clear();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.target = None;
        self.text.clear();
    }

    /// 当前输入里真实存在的文件路径（换行或分号分隔）。
    pub fn paths(&self) -> Vec<PathBuf> {
        crate::zmodem_tab::parse_send_paths(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_collects_existing_paths() {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-dialog-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();

        let mut dialog = ZmodemSendDialog::new();
        dialog.open_for(7);
        dialog.text = format!(
            "{}\n{}\n{};",
            a.display(),
            dir.join("missing").display(),
            b.display()
        );
        assert_eq!(dialog.paths(), vec![a, b]);

        dialog.close();
        assert!(!dialog.open);
        assert!(dialog.target.is_none());
        assert!(dialog.text.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
