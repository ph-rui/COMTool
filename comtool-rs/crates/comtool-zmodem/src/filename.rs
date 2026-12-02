//! 接收文件名净化、重名去重与 ZFILE 元数据解析。
//!
//! 行为对齐 C# `ZmodemFileName`：只保留 basename、替换 Windows 非法字符、
//! 丢弃控制字符、避开 Windows 保留名、限长 200。

use std::path::{Path, PathBuf};

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const INVALID_CHARS: [char; 9] = ['<', '>', ':', '"', '|', '?', '*', '/', '\\'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMeta {
    pub name: String,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
    pub mode: Option<u32>,
    pub serial: Option<u64>,
}

pub fn decode_name(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).into_owned()
}

pub fn sanitize_basename(name: &str) -> String {
    let normalized = name.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");

    let mut cleaned = String::with_capacity(base.len());
    for character in base.chars() {
        let code = character as u32;
        if code < 0x20 || code == 0x7F {
            continue;
        }
        if INVALID_CHARS.contains(&character) {
            cleaned.push('_');
        } else {
            cleaned.push(character);
        }
    }

    let mut name = cleaned.trim_matches([' ', '.']).to_string();
    if name.is_empty() || name == "." || name == ".." {
        return "download".to_string();
    }

    let stem = Path::new(&name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        name.push('_');
    }

    if name.chars().count() > 200 {
        let extension = Path::new(&name)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let extension_len = extension.chars().count();
        let keep = 200usize.saturating_sub(extension_len).max(1);
        let stem: String = name.chars().take(keep).collect();
        name = format!("{stem}{extension}");
    }

    if name.is_empty() {
        "download".to_string()
    } else {
        name
    }
}

pub fn unique_path(directory: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(directory).expect("create ZMODEM output directory");
    let base_name = sanitize_basename(name);
    let candidate = directory.join(&base_name);
    if !candidate.exists() {
        return candidate;
    }

    let path = Path::new(&base_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&base_name)
        .to_string();
    let extension = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for index in 1u32.. {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("u32 序号耗尽")
}

pub fn parse_metadata(payload: &[u8]) -> FileMeta {
    let separator = payload.iter().position(|&b| b == 0);
    let (name_raw, rest_raw) = match separator {
        Some(index) => (&payload[..index], &payload[index + 1..]),
        None => (payload, &[][..]),
    };
    let name = sanitize_basename(&decode_name(name_raw));

    let parts: Vec<&[u8]> = rest_raw
        .split(|b| b.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .collect();

    FileMeta {
        name,
        size: parse_int(parts.first().copied(), 10),
        mtime: parse_int(parts.get(1).copied(), 8),
        mode: parse_int(parts.get(2).copied(), 8).map(|v| v as u32),
        serial: parse_int(parts.get(3).copied(), 10),
    }
}

fn parse_int(raw: Option<&[u8]>, radix: u32) -> Option<u64> {
    let raw = raw?;
    let text = std::str::from_utf8(raw).ok()?;
    u64::from_str_radix(text, radix).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "comtool-zm-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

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
        assert_eq!(sanitize_basename("NUL.bin"), "NUL.bin_");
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
        assert_eq!(first.file_name().unwrap(), "file.txt");
        std::fs::write(&first, b"x").unwrap();
        let second = unique_path(&dir, "file.txt");
        assert_ne!(first, second);
        assert!(
            second
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("file")
        );
        assert!(second.extension().is_some_and(|e| e == "txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn metadata_uses_octal_time_and_mode() {
        let mut payload = b"file.bin\0".to_vec();
        payload.extend_from_slice(b"123 1700000000 100644 0");
        let m = parse_metadata(&payload);
        assert_eq!(m.name, "file.bin");
        assert_eq!(m.size, Some(123));
        assert_eq!(m.mtime, Some(u64::from_str_radix("1700000000", 8).unwrap()));
        assert_eq!(m.mode, Some(u32::from_str_radix("100644", 8).unwrap()));
        assert_eq!(m.serial, Some(0));
    }

    #[test]
    fn metadata_name_with_spaces_and_missing_fields() {
        let m = parse_metadata(b"my file.txt\x000042 0 0 0");
        assert_eq!(m.name, "my file.txt");
        assert_eq!(m.size, Some(42));
        assert_eq!(parse_metadata(b"ok.txt\0").size, None);
        assert_eq!(parse_metadata(b"ok.txt\0abc 0 0 0").size, None);
    }

    #[test]
    fn metadata_sanitizes_name() {
        let mut payload = b"../evil.txt\0".to_vec();
        payload.extend_from_slice(b"1 0 0 0");
        let m = parse_metadata(&payload);
        assert_eq!(m.name, "evil.txt");
    }
}
