//! 纯 Rust Base64 编解码共享原语（供附件上传、媒体模块与外部会话导入复用）。

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 将字节切片编码为标准 Base64 字符串。
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        let idx0 = ((triple >> 18) & 0x3F) as usize;
        let idx1 = ((triple >> 12) & 0x3F) as usize;
        let idx2 = ((triple >> 6) & 0x3F) as usize;
        let idx3 = (triple & 0x3F) as usize;
        out.push(ALPHABET[idx0] as char);
        out.push(ALPHABET[idx1] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[idx2] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[idx3] as char
        } else {
            '='
        });
    }
    out
}

/// 将标准或含换行/空格的 Base64 字符串解码为原始字节；遇到非法字符返回 `None`。
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut rev = [255u8; 256];
    for (i, &c) in ALPHABET.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    for ch in input.bytes() {
        if matches!(ch, b'=' | b'\n' | b'\r' | b' ' | b'\t') {
            continue;
        }
        let v = rev[ch as usize];
        if v == 255 {
            return None;
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}
