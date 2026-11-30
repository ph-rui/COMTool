//! 标签页状态管理（纯逻辑，无 UI 依赖，可 headless 单测）。
//!
//! 每个 Tab 持有独立的 Term / CjkOffset / 连接，切 tab 不丢任何状态
//! （对齐 C# 版：切 tab 只换显示，不销毁 TerminalView 状态）。

use comtool_conn::{Conn, ConnStatus};
use comtool_term::{CjkOffset, Term};

/// 新建一个空白标签页（未连接）。
pub struct TabBuilder {
    id: u64,
    title: String,
    cols: u16,
    rows: u16,
    scrollback: u32,
}

impl TabBuilder {
    pub fn new(id: u64, title: &str, cols: u16, rows: u16, scrollback: u32) -> Self {
        TabBuilder {
            id,
            title: title.to_string(),
            cols,
            rows,
            scrollback,
        }
    }

    pub fn build(self) -> Tab {
        Tab {
            id: self.id,
            title: self.title,
            term: Term::new(self.cols, self.rows, self.scrollback),
            off: CjkOffset::new(),
            scroll: 0,
            conn: None,
            status: ConnStatus::Closed(String::new()),
        }
    }
}

/// 单个终端标签页的全部可变状态。
pub struct Tab {
    pub id: u64,
    pub title: String,
    /// 终端仿真核心（含 grid + 光标 + 历史）。
    pub term: Term,
    /// CJK ink 居中偏移缓存（按字体+字符）。
    pub off: CjkOffset,
    /// 用户回滚量（行），0 = 跟随底部。
    pub scroll: i32,
    /// 活动连接（串口或 SSH）；None = 未连接。
    pub conn: Option<Box<dyn Conn>>,
    /// 最近一次同步的连接状态（UI 状态栏显示用）。
    pub status: ConnStatus,
}

impl Tab {
    /// 消费连接接收队列到终端（非阻塞，一次 drain）。返回本次写入字节数。
    pub fn pump_rx(&mut self) -> usize {
        let mut n = 0usize;
        if let Some(conn) = self.conn.as_ref() {
            let rx = conn.rx();
            while let Ok(chunk) = rx.try_recv() {
                self.term.write(&chunk);
                n += chunk.len();
            }
        }
        n
    }

    /// 按键转 xterm 字节写入连接；无连接时只更新本地回显（回环调试）。
    pub fn send_key(&mut self, bytes: &[u8]) -> usize {
        if let Some(conn) = self.conn.as_ref() {
            conn.tx(bytes);
        } else {
            // 未连接：本地回显，便于冒烟测试验证键映射
            self.term.write(bytes);
        }
        bytes.len()
    }

    /// 同步连接状态（UI 每帧或事件驱动调用）。
    pub fn sync_status(&mut self) {
        if let Some(conn) = self.conn.as_ref() {
            self.status = conn.status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comtool_core::AppConfig;

    #[test]
    fn tab_switch_preserves_state() {
        let mut tabs: Vec<Tab> = vec![
            TabBuilder::new(1, "com1", 80, 24, 1000).build(),
            TabBuilder::new(2, "com2", 80, 24, 1000).build(),
        ];
        tabs[0].term.write(b"hello tab0\r\n");
        tabs[1].term.write(b"world tab1\r\n");

        // 切到 tab1 再切回 tab0：内容必须保留
        let active: usize = 1;
        let _ = &mut tabs[active];
        let active: usize = 0;
        let visible = tabs[active].term.visible_text();
        assert!(
            visible.iter().any(|l| l.contains("hello tab0")),
            "tab0 内容丢失: {visible:?}"
        );
        assert!(
            tabs[1].term.visible_text().iter().any(|l| l.contains("world tab1")),
            "tab1 内容丢失"
        );
    }

    #[test]
    fn pump_rx_without_conn_is_noop() {
        let mut tab = TabBuilder::new(1, "t", 10, 4, 100).build();
        assert_eq!(tab.pump_rx(), 0);
        assert!(tab.term.visible_text().iter().all(|l| l.is_empty()));
    }

    #[test]
    fn send_key_without_conn_echoes_locally() {
        let mut tab = TabBuilder::new(1, "t", 20, 4, 100).build();
        let bytes = comtool_term::key_to_bytes(comtool_term::Key::Char('a'), Default::default());
        tab.send_key(&bytes);
        assert!(tab.term.visible_text().iter().any(|l| l.contains('a')));
    }

    #[test]
    fn default_config_loads_empty_ok() {
        let cfg = AppConfig::default();
        assert!(cfg.serial_sessions.is_empty());
        assert!(cfg.ssh_sessions.is_empty());
    }
}
