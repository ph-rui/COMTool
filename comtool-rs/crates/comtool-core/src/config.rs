//! config.json 模型：与 C# 版 `ComtoolConfig` schema 双向兼容。
//!
//! 已知字段显式建模（M1 只用到 serial/ssh 会话），其余顶层字段经
//! `#[serde(flatten)] extra` 原样保留并回写 → C# 版（JsonExtensionData）
//! 与 Rust 版可共用同一份文件，互不丢字段。

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("config IO failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("config JSON parse failed: {0}")]
    Json(#[from] serde_json::Error),
}

// ---- 默认值（与 C# ComtoolConfig 属性初始值一致） ----

fn def_version() -> u32 {
    3
}
fn def_skin() -> String {
    "light".into()
}
fn def_locale() -> String {
    "en".into()
}
fn def_encoding() -> String {
    "UTF-8".into()
}
fn def_conn_id() -> String {
    "serial".into()
}
fn def_baudrate() -> u32 {
    115200
}
fn def_bytesize() -> u8 {
    8
}
fn def_parity() -> String {
    "None".into()
}
fn def_stopbits() -> String {
    "1".into()
}
fn def_flowcontrol() -> String {
    "None".into()
}
fn def_ssh_port() -> u16 {
    22
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SerialParams {
    #[serde(default)]
    pub port: String,
    #[serde(default = "def_baudrate")]
    pub baudrate: u32,
    #[serde(default = "def_bytesize")]
    pub bytesize: u8,
    #[serde(default = "def_parity")]
    pub parity: String,
    #[serde(default = "def_stopbits")]
    pub stopbits: String,
    #[serde(default = "def_flowcontrol")]
    pub flowcontrol: String,
    #[serde(default)]
    pub rts: bool,
    #[serde(default)]
    pub dtr: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for SerialParams {
    fn default() -> Self {
        Self {
            port: String::new(),
            baudrate: def_baudrate(),
            bytesize: def_bytesize(),
            parity: def_parity(),
            stopbits: def_stopbits(),
            flowcontrol: def_flowcontrol(),
            rts: false,
            dtr: false,
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SerialSession {
    #[serde(default)]
    pub port: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub serial: SerialParams,
    #[serde(default)]
    pub updated: i64,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SshSession {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub host: String,
    #[serde(default = "def_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub alias: String,
    /// 私钥文件路径（PEM）。空 = 仅密码认证。
    #[serde(rename = "ssh_key", default)]
    pub ssh_key: String,
    /// DPAPI 加密后的密码（base64）；空 = 无密码。
    #[serde(rename = "passwd_enc", default)]
    pub passwd_enc: String,
    #[serde(default)]
    pub monitor: bool,
    #[serde(default)]
    pub updated: i64,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(rename = "version", default = "def_version")]
    pub version: u32,
    #[serde(rename = "skin", default = "def_skin")]
    pub skin: String,
    #[serde(rename = "locale", default = "def_locale")]
    pub locale: String,
    #[serde(rename = "encoding", default = "def_encoding")]
    pub encoding: String,
    #[serde(rename = "connId", default = "def_conn_id")]
    pub conn_id: String,
    #[serde(rename = "serialSessions", default)]
    pub serial_sessions: Vec<SerialSession>,
    #[serde(rename = "sshSessions", default)]
    pub ssh_sessions: Vec<SshSession>,
    /// 其余未知顶层字段原样保留（C# JsonExtensionData 对等语义）。
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: def_version(),
            skin: def_skin(),
            locale: def_locale(),
            encoding: def_encoding(),
            conn_id: def_conn_id(),
            serial_sessions: Vec::new(),
            ssh_sessions: Vec::new(),
            extra: HashMap::new(),
        }
    }
}

impl AppConfig {
    /// 从磁盘读取；文件不存在返回空配置（与 C# 版"首次启动"行为一致）。
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// 写回磁盘；未知字段经 `extra` 原样保留。
    /// 缩进为 2 空格（serde pretty）；JSON 语义与 C# 版 4 空格输出等价，
    /// C# 端 System.Text.Json 读回不受空白影响。
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json + "\n")?;
        Ok(())
    }
}

/// 配置目录：`COMTOOL_AVALONIA_CONFIG_DIR` 覆盖 →
/// Windows `%APPDATA%\COMTool-Avalonia` / 其他 `~/.config/comtool-avalonia`
/// （与 C# `ConfigPaths.AvaloniaConfigDirectory` 一致）。
pub fn config_dir() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("COMTOOL_AVALONIA_CONFIG_DIR") {
        if !p.is_empty() {
            return std::path::PathBuf::from(p);
        }
    }
    #[cfg(windows)]
    {
        let appdata = std::env::var("APPDATA").unwrap_or_default();
        std::path::PathBuf::from(appdata).join("COMTool-Avalonia")
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        std::path::Path::new(&home).join(".config/comtool-avalonia")
    }
}

pub fn config_file() -> std::path::PathBuf {
    config_dir().join("config.json")
}
