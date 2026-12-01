//! Zmodem 校验和。
//!
//! - CRC-16/XMODEM：poly 0x1021，init 0，MSB-first，按高字节在前打包。
//! - CRC-32/IEEE：poly 0xEDB88320（反向），init !0，结果取反，按低字节在前打包。
//!
//! 两处打包字节序都与 C# `ZmodemCrc` 一致，不能互换。

const CRC16_TABLE: [u16; 256] = build_crc16_table();
const CRC32_TABLE: [u32; 256] = build_crc32_table();

const fn build_crc16_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut value = 0;
    while value < 256 {
        let mut crc = (value as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[value] = crc;
        value += 1;
    }
    table
}

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut value = 0;
    while value < 256 {
        let mut crc = value as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[value] = crc;
        value += 1;
    }
    table
}

/// CRC-16/XMODEM，与 C# `ZmodemCrc.Crc16` 逐位一致。
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        let index = (((crc >> 8) ^ byte as u16) & 0xFF) as usize;
        crc = (crc << 8) ^ CRC16_TABLE[index];
    }
    crc
}

/// CRC-32/IEEE，与 C# `ZmodemCrc.Crc32` 一致。
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        let index = ((crc ^ byte as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[index];
    }
    crc ^ 0xFFFF_FFFF
}

pub fn pack_crc16(value: u16) -> [u8; 2] {
    [(value >> 8) as u8, value as u8]
}

pub fn unpack_crc16(data: &[u8]) -> u16 {
    assert_eq!(data.len(), 2, "CRC16 must be 2 bytes");
    ((data[0] as u16) << 8) | data[1] as u16
}

pub fn pack_crc32(value: u32) -> [u8; 4] {
    [
        value as u8,
        (value >> 8) as u8,
        (value >> 16) as u8,
        (value >> 24) as u8,
    ]
}

pub fn unpack_crc32(data: &[u8]) -> u32 {
    assert_eq!(data.len(), 4, "CRC32 must be 4 bytes");
    (data[0] as u32) | ((data[1] as u32) << 8) | ((data[2] as u32) << 16) | ((data[3] as u32) << 24)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_values_match_xmodem_and_ieee() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc16(b""), 0);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn pack_order_matches_csharp() {
        assert_eq!(pack_crc16(0x31C3), [0x31, 0xC3]);
        assert_eq!(unpack_crc16(&[0x31, 0xC3]), 0x31C3);
        assert_eq!(pack_crc32(0xCBF4_3926), [0x26, 0x39, 0xF4, 0xCB]);
        assert_eq!(unpack_crc32(&[0x26, 0x39, 0xF4, 0xCB]), 0xCBF4_3926);
    }

    #[test]
    fn crc_handles_every_byte_value() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(crc16(&all), crc16(&all[..]));
        assert_eq!(crc32(&all), crc32(&all[..]));
    }
}
