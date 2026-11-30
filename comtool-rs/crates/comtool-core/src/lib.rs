//! comtool-core：配置/会话模型、凭据（DPAPI）、公共类型。
//!
//! 与 C# 版 `COMTool.Core` 对应；config.json 双向兼容
//! （`%APPDATA%\COMTool-Avalonia\config.json`，未知字段原样保留）。

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_smoke() {
        assert!(!VERSION.is_empty());
    }
}
