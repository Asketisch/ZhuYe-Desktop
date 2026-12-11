//! PKCE (RFC 7636)、随机状态令牌、JWT 声明解码与持久化本机设备标识辅助。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

const B64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// 将字节切片编码为无填充 Base64URL（RFC 4648 §5）。
pub fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(B64URL_ALPHABET[b0 >> 2] as char);
        out.push(B64URL_ALPHABET[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(B64URL_ALPHABET[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
        }
        if chunk.len() > 2 {
            out.push(B64URL_ALPHABET[b2 & 0x3f] as char);
        }
    }
    out
}

/// 解码无填充或带 `=` 填充的 Base64URL 字符串。
pub fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let trimmed = input.trim().trim_end_matches('=');
    let mut out = Vec::with_capacity(trimmed.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in trimmed.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// 生成至少 `byte_len` 字节的随机 URL 安全令牌（基于密码学随机 UUIDv4）。
pub fn random_token(byte_len: usize) -> String {
    let mut bytes = Vec::with_capacity(byte_len + 16);
    while bytes.len() < byte_len {
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    bytes.truncate(byte_len);
    base64url_encode(&bytes)
}

/// 生成恰好 `byte_len` 字节（`2 * byte_len` 位小写十六进制）的密码学随机令牌。
pub fn random_hex(byte_len: usize) -> String {
    let mut bytes = Vec::with_capacity(byte_len + 16);
    while bytes.len() < byte_len {
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    bytes.truncate(byte_len);
    let mut hex = String::with_capacity(byte_len * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// 生成 RFC 7636 S256 PKCE `(verifier, challenge)` 对。
pub fn generate_pkce_pair() -> (String, String) {
    let verifier = random_token(48);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = base64url_encode(digest.as_slice());
    (verifier, challenge)
}

/// 计算短 SHA-256 十六进制指纹（用于构造稳定的 `SecretStore` 键名）。
pub fn short_sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut hex = String::with_capacity(16);
    for b in &digest.as_slice()[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// 解析 JWT 中间 payload 段 JSON（不验签，仅提取身份声明供展示与作用域复核）。
pub fn decode_jwt_claims(jwt: &str) -> Option<serde_json::Value> {
    let mut parts = jwt.split('.');
    let _hdr = parts.next()?;
    let payload_b64 = parts.next()?;
    let raw = base64url_decode(payload_b64)?;
    serde_json::from_slice(&raw).ok()
}

/// 在用户数据目录读取或生成 0600 持久化的本机 UUIDv4（`urn_prefix = true` 时带 `urn:uuid:`）。
pub fn ensure_persisted_uuid(filename: &str, urn_prefix: bool) -> String {
    let path = zhuye_config::data_path_or_relative(&[filename]);
    ensure_persisted_uuid_at(&path, urn_prefix)
}

pub fn ensure_persisted_uuid_at(path: &PathBuf, urn_prefix: bool) -> String {
    if let Ok(raw) = std::fs::read_to_string(path) {
        let trimmed = raw.trim().to_string();
        if !trimmed.is_empty()
            && (!urn_prefix || trimmed.starts_with("urn:uuid:"))
            && (urn_prefix || uuid::Uuid::parse_str(&trimmed).is_ok())
        {
            return trimmed;
        }
    }
    let raw_id = uuid::Uuid::new_v4().to_string();
    let value = if urn_prefix {
        format!("urn:uuid:{raw_id}")
    } else {
        raw_id
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if let Ok(mut f) = opts.open(path) {
        let _ = writeln!(f, "{value}");
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_sha256_of_verifier() {
        let (verifier, challenge) = generate_pkce_pair();
        assert!(verifier.len() >= 43);
        let expected = base64url_encode(Sha256::digest(verifier.as_bytes()).as_slice());
        assert_eq!(challenge, expected);
        assert!(!challenge.contains('='));
    }

    #[test]
    fn jwt_claims_decodes_payload() {
        let hdr = base64url_encode(br#"{"alg":"RS256"}"#);
        let body = base64url_encode(br#"{"sub":"u1","email":"a@b.com"}"#);
        let jwt = format!("{hdr}.{body}.sig");
        let claims = decode_jwt_claims(&jwt).unwrap();
        assert_eq!(claims["sub"], "u1");
        assert_eq!(claims["email"], "a@b.com");
    }

    #[test]
    fn persisted_uuid_reuses_same_file_across_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host-id");
        let first = ensure_persisted_uuid_at(&path, true);
        let second = ensure_persisted_uuid_at(&path, true);
        assert!(first.starts_with("urn:uuid:"));
        assert_eq!(first, second);
    }
}
