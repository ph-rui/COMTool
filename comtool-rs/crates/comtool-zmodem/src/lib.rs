//! comtool-zmodem：Zmodem 协议引擎（检测 / 编解码 / 收发 / CRC）。
//!
//! 对应 C# 程序集 `COMTool.Zmodem`。本 crate 只处理字节流与事件，
//! 不依赖 UI 或具体连接实现；调用方把收到的字节喂给检测器/会话，
//! 并把会话的出站字节写回对端。

pub mod codec;
pub mod crc;
pub mod detector;
pub mod filename;
pub mod io;
pub mod keyword;
pub mod reader;
pub mod receiver;
pub mod sender;
pub mod session;

pub use codec::{
    FRAME_ZABORT, FRAME_ZACK, FRAME_ZCAN, FRAME_ZDATA, FRAME_ZEOF, FRAME_ZFILE, FRAME_ZFIN,
    FRAME_ZNAK, FRAME_ZRINIT, FRAME_ZRPOS, FRAME_ZRQINIT, FRAME_ZSKIP, HeaderParseResult,
    HeaderParseStatus, SUBPACKET_ZCRCE, SUBPACKET_ZCRCG, SUBPACKET_ZCRCQ, SUBPACKET_ZCRCW, XOFF,
    XOFF_HIGH, XON, XON_HIGH, ZDLE, ZError, ZHeader, ZPAD, ZRINIT_CANFC32, ZRINIT_CANFDX,
    ZRINIT_CANOVIO, ZSubpacket, encode_binary_header, encode_hex_header, encode_subpacket,
    encode_zdle, pack_offset, parse_header_at, parse_subpacket, unpack_offset, zdle_decode,
    zdle_encode,
};
pub use crc::{crc16, crc32, pack_crc16, pack_crc32, unpack_crc16, unpack_crc32};
pub use detector::{Detection, DetectionResult, Detector, Direction};
pub use filename::{FileMeta, decode_name, parse_metadata, sanitize_basename, unique_path};
pub use io::Io;
pub use keyword::{FLUSH_MS, HOLD_LIMIT, KeywordHighlighter};
pub use reader::Reader;
pub use receiver::{ReceivedFile, Receiver, Reporter};
pub use sender::{Sender, SenderOptions};
pub use session::{Session, SessionEvent, TransferResult, temp_output_dir};

#[cfg(test)]
pub(crate) mod testutil;
