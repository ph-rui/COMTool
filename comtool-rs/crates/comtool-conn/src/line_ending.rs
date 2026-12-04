//! 终端行尾仿真（C# `PtyLineEndingStream.LineEndingStream` 的纯字节等价实现）。
//!
//! 对齐 MobaXterm「实时终端重配置 → 终端」两项（默认均关闭）：
//! - `implicit_cr_in_lf`：收到裸 `\n` 时先补 `\r`；
//! - `implicit_lf_in_cr`：收到裸 `\r` 时补 `\n`，`\r\n` 成对时不重复补。
//!
//! 变换只作用于显示字节：调用方应把它放在 Zmodem 解包之后（`Tab::pump_rx`
//! 消费 `zmodem.feed()` 的返回值），二进制传输不经过这里。块尾的裸 `\r`
//! 需要 1 字节前瞻，因此按 C# 语义扣留到下一次 `transform`，连接结束用
//! `finish` 结算；跨块 `\r`/`\n` 不会被误判成两个换行。

/// 两项行尾仿真的实时开关（对应 C# `LineEndingOptions`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineEndingOptions {
    pub implicit_cr_in_lf: bool,
    pub implicit_lf_in_cr: bool,
}

/// 有状态的字节变换器；一个终端连接一份，跨读块保留待决 `\r`。
#[derive(Clone, Debug, Default)]
pub struct LineEndingFilter {
    options: LineEndingOptions,
    pending_cr: bool,
}

impl LineEndingFilter {
    pub fn new(options: LineEndingOptions) -> Self {
        Self {
            options,
            pending_cr: false,
        }
    }

    pub fn set_options(&mut self, options: LineEndingOptions) {
        self.options = options;
    }

    pub fn options(&self) -> LineEndingOptions {
        self.options
    }

    /// 追加 `input` 的变换结果到 `out`。块尾裸 `\r` 扣留到下一次调用。
    pub fn transform(&mut self, input: &[u8], out: &mut Vec<u8>) {
        let cr_in_lf = self.options.implicit_cr_in_lf;
        let lf_in_cr = self.options.implicit_lf_in_cr;

        // 快路径：两项都关且无扣留字节，整块直通（C# 同）。
        if !cr_in_lf && !lf_in_cr && !self.pending_cr {
            out.extend_from_slice(input);
            return;
        }

        for &b in input {
            if self.pending_cr {
                self.pending_cr = false;
                out.push(b'\r');
                if b == b'\n' {
                    // \r\n 成对：一个换行，不再补。
                    out.push(b'\n');
                    continue;
                }
                if lf_in_cr {
                    out.push(b'\n'); // 裸 \r → 补 LF
                }
                // 落到下方正常处理当前字节 b。
            }

            match b {
                b'\r' => {
                    if lf_in_cr {
                        self.pending_cr = true; // 扣留，等下一字节
                    } else {
                        out.push(b'\r');
                    }
                }
                b'\n' => {
                    if cr_in_lf {
                        out.push(b'\r');
                    }
                    out.push(b'\n');
                }
                _ => out.push(b),
            }
        }
    }

    /// 连接结束：结算扣留的 `\r`（C# `LineEndingStream` 的 EOF 分支）。
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        if !self.pending_cr {
            return;
        }
        self.pending_cr = false;
        out.push(b'\r');
        if self.options.implicit_lf_in_cr {
            out.push(b'\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xform(input: &[u8], cr_in_lf: bool, lf_in_cr: bool) -> Vec<u8> {
        let mut filter = LineEndingFilter::new(LineEndingOptions {
            implicit_cr_in_lf: cr_in_lf,
            implicit_lf_in_cr: lf_in_cr,
        });
        let mut out = Vec::new();
        filter.transform(input, &mut out);
        filter.finish(&mut out);
        out
    }

    #[test]
    fn both_off_passthrough_byte_for_byte() {
        assert_eq!(xform(b"a\r\nb", false, false), b"a\r\nb");
        assert_eq!(xform(b"a\rb", false, false), b"a\rb");
        assert_eq!(xform(b"a\nb", false, false), b"a\nb");
        assert_eq!(xform(b"plain", false, false), b"plain");
    }

    #[test]
    fn both_on_single_line_endings_become_crlf() {
        assert_eq!(xform(b"a\nb", true, true), b"a\r\nb");
        assert_eq!(xform(b"a\r\nb", true, true), b"a\r\nb");
        assert_eq!(xform(b"a\rb", true, true), b"a\r\nb");
        assert_eq!(xform(b"a\n", true, true), b"a\r\n");
    }

    #[test]
    fn only_cr_in_lf_adds_cr_before_lf() {
        assert_eq!(xform(b"a\nb", true, false), b"a\r\nb");
        // \r 原样保留 + \n 补 \r：终端侧 \r\r\n 与 \r\n 渲染等价。
        assert_eq!(xform(b"a\r\nb", true, false), b"a\r\r\nb");
    }

    #[test]
    fn only_lf_in_cr_adds_lf_after_lone_cr() {
        assert_eq!(xform(b"a\rb", false, true), b"a\r\nb");
        assert_eq!(xform(b"a\r\nb", false, true), b"a\r\nb");
        assert_eq!(xform(b"abc\r", false, true), b"abc\r\n");
        assert_eq!(xform(b"abc\r", false, false), b"abc\r");
    }

    #[test]
    fn crlf_split_across_chunks_is_one_pair() {
        // \r 在块尾、\n 在下一块：不得误判为裸 \r 而多补 LF。
        let mut filter = LineEndingFilter::new(LineEndingOptions {
            implicit_cr_in_lf: true,
            implicit_lf_in_cr: true,
        });
        let mut out = Vec::new();
        for b in b"a\r\nb" {
            filter.transform(std::slice::from_ref(b), &mut out);
        }
        filter.finish(&mut out);
        assert_eq!(out, b"a\r\nb");
    }

    #[test]
    fn pending_cr_is_released_before_following_text() {
        let mut filter = LineEndingFilter::new(LineEndingOptions {
            implicit_cr_in_lf: false,
            implicit_lf_in_cr: true,
        });
        let mut out = Vec::new();
        filter.transform(b"abc\r", &mut out);
        assert_eq!(out, b"abc", "块尾裸 CR 扣留，先交付可确定部分");
        filter.transform(b"x", &mut out);
        assert_eq!(out, b"abc\r\nx");
    }

    #[test]
    fn toggling_options_live_switches_behavior() {
        let mut filter = LineEndingFilter::new(LineEndingOptions::default());
        let mut out = Vec::new();
        filter.transform(b"a\rb", &mut out);
        assert_eq!(out, b"a\rb");

        filter.set_options(LineEndingOptions {
            implicit_cr_in_lf: false,
            implicit_lf_in_cr: true,
        });
        filter.transform(b"c\rd", &mut out);
        assert_eq!(out, b"a\rbc\r\nd");

        filter.set_options(LineEndingOptions::default());
        filter.transform(b"e\rf", &mut out);
        assert_eq!(out, b"a\rbc\r\nde\rf");
    }
}
