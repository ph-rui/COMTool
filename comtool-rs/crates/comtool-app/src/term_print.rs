//! 终端打印（C# `TerminalPrint`）。
//!
//! Avalonia/egui 都没有跨平台打印 API。与 C# 相同：文本先落临时 UTF-8 文件，
//! 再起 Windows PowerShell + WinForms `PrintDialog` 打印，保持系统打印对话框
//! 的行为一致。`powershell.exe` 通过 `std::process` 启动，不新增依赖。
//!
//! 调用方应把 [`print_text`] 放到后台线程执行：系统打印对话框打开期间
//! 该函数会阻塞，不能卡住 UI 帧。

/// 当前平台是否支持打印。
pub const SUPPORTED: bool = cfg!(windows);

const PATH_TOKEN: &str = "__COMTOOL_PRINT_FILE__";

/// PowerShell 打印脚本模板（C# `BuildScript` 逐行等价）。
const SCRIPT_TEMPLATE: &str = r#"$ProgressPreference = 'SilentlyContinue'
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$lines = [System.IO.File]::ReadAllLines('__COMTOOL_PRINT_FILE__', [System.Text.Encoding]::UTF8)
$doc = New-Object System.Windows.Forms.PrintDocument
$doc.DocumentName = 'COMTool terminal output'
$font = New-Object System.Drawing.Font('Consolas', 10)
$idx = 0
$handler = [System.EventHandler[System.Windows.Forms.PrintPageEventArgs]]{
    param($s, $e)
    $g = $e.Graphics
    $y = $e.MarginBounds.Top
    $more = $false
    while ($idx -lt $lines.Count) {
        if ($y -gt $e.MarginBounds.Bottom) { $more = $true; break }
        $g.DrawString($lines[$idx], $font, [System.Drawing.Brushes]::Black, $e.MarginBounds.Left, $y)
        $idx++
        $y += 16
    }
    $e.HasMorePages = $more
}
$doc.PrintPage += $handler
$dlg = New-Object System.Windows.Forms.PrintDialog
$dlg.Document = $doc
$dlg.UsePageDialog = $false
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    $doc.PrinterSettings = $dlg.PrinterSettings
    [void]$doc.Print()
}
exit 0
"#;

/// 生成打印脚本；路径中的单引号按 PowerShell 规则翻倍。
pub fn build_script(text_file: &str) -> String {
    SCRIPT_TEMPLATE.replace(PATH_TOKEN, &text_file.replace('\'', "''"))
}

/// 标准 Base64（`-EncodedCommand` 需要 UTF-16LE 字节）。
#[cfg(any(windows, test))]
fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(any(windows, test))]
fn encoded_command(script: &str) -> String {
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    base64_encode(&utf16)
}

/// 剔除 PowerShell CLIXML 包裹与空行，只留真实输出（C# `TrimNoise`）。
pub fn trim_noise(text: &str) -> String {
    let head = text.split("#< CLIXML").next().unwrap_or("");
    let mut lines: Vec<&str> = head
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("<Obj") && !l.contains("RefId"))
        .collect();
    lines.dedup();
    lines.join(" | ")
}

#[cfg(windows)]
fn first_non_empty(first: &str, second: &str) -> String {
    for source in [first, second] {
        for line in source.lines() {
            let line = line.trim();
            if !line.is_empty() {
                return line.to_string();
            }
        }
    }
    "未知错误".to_string()
}

#[cfg(windows)]
fn temp_path() -> std::path::PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("comtool-print-{}-{stamp}.txt", std::process::id()))
}

/// 打印文本，返回 `(是否成功, 状态消息)`。会阻塞到系统打印对话框关闭。
pub fn print_text(text: &str) -> (bool, String) {
    #[cfg(not(windows))]
    {
        let _ = text;
        (false, "打印仅支持 Windows 系统".to_string())
    }
    #[cfg(windows)]
    {
        let path = temp_path();
        if let Err(e) = std::fs::write(&path, text.as_bytes()) {
            return (false, format!("打印失败：{e}"));
        }
        let script = build_script(&path.to_string_lossy());
        let encoded = encoded_command(&script);
        let output = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                &encoded,
            ])
            .output();
        let _ = std::fs::remove_file(&path);
        match output {
            Ok(out) if out.status.success() => (true, "已发送打印任务".to_string()),
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                (
                    false,
                    format!("打印失败：{}", first_non_empty(&err, &stdout)),
                )
            }
            Err(e) => (false, format!("打印失败：{e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_replaces_path_and_escapes_quotes() {
        let script = build_script(r"C:\Users\o'brien\print.txt");
        assert!(!script.contains(PATH_TOKEN));
        assert!(script.contains(r"C:\Users\o''brien\print.txt"));
        assert!(script.contains("System.Windows.Forms.PrintDialog"));
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        // "A" 的 UTF-16LE 为 41 00 → "QQA="。
        assert_eq!(encoded_command("A"), "QQA=");
    }

    #[test]
    fn trim_noise_drops_clixml_and_blank_lines() {
        let noisy = "\nfirst\n\nsecond\n#< CLIXML\n<Obj RefId=\"0\">x</Obj>";
        assert_eq!(trim_noise(noisy), "first | second");
    }

    #[cfg(not(windows))]
    #[test]
    fn unsupported_platform_reports_failure() {
        assert_eq!(
            print_text("x"),
            (false, "打印仅支持 Windows 系统".to_string())
        );
    }
}
