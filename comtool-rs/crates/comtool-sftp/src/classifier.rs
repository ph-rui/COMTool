//! 按扩展名判断远端文件的打开方式（对齐 C# `RemoteFileClassifier`）。

/// 文件类别，决定双击时用哪个查看器。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Text,
    Other,
}

const IMAGE_EXTENSIONS: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp", ".tiff", ".tif", ".svg", ".ico",
];

const TEXT_EXTENSIONS: &[&str] = &[
    ".txt",
    ".log",
    ".md",
    ".c",
    ".h",
    ".cpp",
    ".hpp",
    ".cs",
    ".py",
    ".sh",
    ".bash",
    ".zsh",
    ".json",
    ".xml",
    ".yaml",
    ".yml",
    ".ini",
    ".conf",
    ".cfg",
    ".properties",
    ".csv",
    ".tsv",
    ".html",
    ".css",
    ".js",
    ".ts",
    ".java",
    ".go",
    ".rs",
    ".rb",
    ".pl",
    ".php",
    ".sql",
    ".toml",
    ".tf",
];

/// 无扩展名但按文本打开的整体名字。
const TEXT_NAMES: &[&str] = &[
    "makefile",
    "gitignore",
    ".gitignore",
    ".env",
    "cmakelists.txt",
    "license",
    "readme",
];

/// 判断文件类别；大小写不敏感，无扩展名时比对整体名字。
pub fn classify(file_name: &str) -> FileKind {
    let lower = file_name.to_lowercase();
    let mut extension = match lower.rfind('.') {
        // .NET 的 Path.GetExtension("a.") 返回空串。
        Some(dot) if dot + 1 < lower.len() => &lower[dot..],
        _ => "",
    };

    // 点开头的名字（如 ".gitignore"）整体被 .NET 视为扩展名，
    // 这里同样退化为无扩展名，靠整体名字匹配。
    if extension == lower {
        extension = "";
    }

    if extension.is_empty() {
        return if TEXT_NAMES.contains(&lower.as_str()) {
            FileKind::Text
        } else {
            FileKind::Other
        };
    }

    if IMAGE_EXTENSIONS.contains(&extension) {
        FileKind::Image
    } else if TEXT_EXTENSIONS.contains(&extension) {
        FileKind::Text
    } else {
        FileKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_extensions() {
        assert_eq!(classify("photo.png"), FileKind::Image);
        assert_eq!(classify("x.SVG"), FileKind::Image);
        assert_eq!(classify("a.bmp"), FileKind::Image);
    }

    #[test]
    fn text_extensions() {
        assert_eq!(classify("notes.txt"), FileKind::Text);
        assert_eq!(classify("main.RS"), FileKind::Text);
        assert_eq!(classify("config.TOML"), FileKind::Text);
    }

    #[test]
    fn extensionless_names() {
        assert_eq!(classify("README"), FileKind::Text);
        assert_eq!(classify("Makefile"), FileKind::Text);
        assert_eq!(classify(".gitignore"), FileKind::Text);
        assert_eq!(classify(".env"), FileKind::Text);
        assert_eq!(classify("passwd"), FileKind::Other);
    }

    #[test]
    fn unknown_or_missing_extension_is_other() {
        assert_eq!(classify("x.bin"), FileKind::Other);
        assert_eq!(classify("trailing."), FileKind::Other);
        assert_eq!(classify(""), FileKind::Other);
    }
}
