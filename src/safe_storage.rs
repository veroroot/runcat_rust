//! macOS Electron/Chromium "safe storage" 복호화 (Claude Desktop 토큰을 읽을 때만 쓴다).
//!
//! macOS 의 "v10" 형식: 키체인 비밀값(예: "Claude Safe Storage")으로
//! PBKDF2-HMAC-SHA1(salt "saltysalt", 1003회, 16바이트) 키를 만들고,
//! IV = 공백 16개, PKCS#7 패딩의 AES-128-CBC 로 암호화되어 있다.
//! 시스템 기본 라이브러리(libSystem 의 CommonCrypto)만 쓴다.

use std::ffi::c_void;

const KEY_LEN: usize = 16;
const SALT: &[u8] = b"saltysalt";
const ROUNDS: u32 = 1003;
const IV: [u8; 16] = [b' '; 16];

// CommonCrypto 상수
const K_CC_PBKDF2: u32 = 2;
const K_CC_PRF_HMAC_SHA1: u32 = 1;
#[cfg(test)]
const K_CC_ENCRYPT: u32 = 0;
const K_CC_DECRYPT: u32 = 1;
const K_CC_ALGORITHM_AES: u32 = 0;
const K_CC_OPTION_PKCS7_PADDING: u32 = 1;
const K_CC_SUCCESS: i32 = 0;
const AES_BLOCK: usize = 16;

// libSystem 에 들어 있어 따로 링크할 프레임워크가 없다.
extern "C" {
    fn CCKeyDerivationPBKDF(
        algorithm: u32,
        password: *const u8,
        password_len: usize,
        salt: *const u8,
        salt_len: usize,
        prf: u32,
        rounds: u32,
        derived_key: *mut u8,
        derived_key_len: usize,
    ) -> i32;
    fn CCCrypt(
        op: u32,
        alg: u32,
        options: u32,
        key: *const c_void,
        key_length: usize,
        iv: *const c_void,
        data_in: *const c_void,
        data_in_length: usize,
        data_out: *mut c_void,
        data_out_available: usize,
        data_out_moved: *mut usize,
    ) -> i32;
}

fn pbkdf2_sha1(password: &[u8], salt: &[u8], rounds: u32, len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; len];
    // SAFETY: 모든 포인터는 길이와 함께 넘기는 유효한 슬라이스다.
    let rc = unsafe {
        CCKeyDerivationPBKDF(
            K_CC_PBKDF2,
            password.as_ptr(),
            password.len(),
            salt.as_ptr(),
            salt.len(),
            K_CC_PRF_HMAC_SHA1,
            rounds,
            out.as_mut_ptr(),
            out.len(),
        )
    };
    (rc == K_CC_SUCCESS).then_some(out)
}

fn aes_cbc(op: u32, key: &[u8], iv: &[u8; 16], data: &[u8], padding: bool) -> Option<Vec<u8>> {
    if !matches!(key.len(), 16 | 24 | 32) {
        return None;
    }
    let mut out = vec![0u8; data.len() + AES_BLOCK];
    let mut moved = 0usize;
    // SAFETY: 입력 · 출력 버퍼와 길이가 일치하고, 출력은 패딩 한 블록만큼 여유가 있다.
    let rc = unsafe {
        CCCrypt(
            op,
            K_CC_ALGORITHM_AES,
            if padding { K_CC_OPTION_PKCS7_PADDING } else { 0 },
            key.as_ptr().cast(),
            key.len(),
            iv.as_ptr().cast(),
            data.as_ptr().cast(),
            data.len(),
            out.as_mut_ptr().cast(),
            out.len(),
            &mut moved,
        )
    };
    if rc != K_CC_SUCCESS || moved > out.len() {
        return None;
    }
    out.truncate(moved);
    Some(out)
}

/// 키체인 비밀값 → AES 키
pub fn derive_key(password: &[u8]) -> Option<Vec<u8>> {
    pbkdf2_sha1(password, SALT, ROUNDS, KEY_LEN)
}

/// "v10" + 암호문 → 평문. 형식이 다르거나 키가 틀리면 None.
pub fn decrypt_v10(blob: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    let ct = blob.strip_prefix(b"v10")?;
    if ct.is_empty() || ct.len() % AES_BLOCK != 0 {
        return None;
    }
    aes_cbc(K_CC_DECRYPT, key, &IV, ct, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn pbkdf2_rfc6070() {
        assert_eq!(pbkdf2_sha1(b"password", b"salt", 1, 20).unwrap(), hex("0c60c80f961f0e71f3a9b524af6012062fe037a6"));
        assert_eq!(pbkdf2_sha1(b"password", b"salt", 2, 20).unwrap(), hex("ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957"));
    }

    #[test]
    fn aes128_cbc_nist_vector() {
        // NIST SP 800-38A F.2.1 / F.2.2 첫 블록
        let key = hex("2b7e151628aed2a6abf7158809cf4f3c");
        let iv: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
        let pt = hex("6bc1bee22e409f96e93d7e117393172a");
        let ct = hex("7649abac8119b246cee98e9b12e9197d");
        assert_eq!(aes_cbc(K_CC_ENCRYPT, &key, &iv, &pt, false).unwrap(), ct);
        assert_eq!(aes_cbc(K_CC_DECRYPT, &key, &iv, &ct, false).unwrap(), pt);
    }

    #[test]
    fn v10_blob_from_python_cryptography() {
        // Python (hashlib + cryptography) 으로 같은 방식으로 만든 값
        let key = derive_key(b"test-safe-storage-password").unwrap();
        assert_eq!(key, hex("8d980c26091f4ec99749af7dd4090b2e"));
        let blob = hex(
            "763130c02e56f327bca8f98b263dd1f91d0d28c66f93c7bcdeb179b2420316ef6014526fbd7943f75bddd0eb81a6c47fab883b3c1564d3d41dbbeed7ce67f9e3143cc10769632d3a683f0771fcbdad06aec734dee632019d53e8f03e45885c4cc819fc",
        );
        let plain = decrypt_v10(&blob, &key).unwrap();
        assert_eq!(plain, br#"{"acct:a|app:org:https://api.anthropic.com:user:profile":{"token":"tok","expiresAt":99}}"#.to_vec());
    }

    #[test]
    fn v10_rejects_bad_input() {
        let key = derive_key(b"pw").unwrap();
        let ct = aes_cbc(K_CC_ENCRYPT, &key, &IV, b"hello", true).unwrap();
        let mut blob = b"v10".to_vec();
        blob.extend_from_slice(&ct);
        assert_eq!(decrypt_v10(&blob, &key).unwrap(), b"hello");
        assert!(decrypt_v10(&ct, &key).is_none(), "접두어 없음");
        assert!(decrypt_v10(b"v10", &key).is_none(), "빈 암호문");
        assert!(decrypt_v10(&blob[..blob.len() - 1], &key).is_none(), "블록 길이 아님");
        let wrong = derive_key(b"other").unwrap();
        assert_ne!(decrypt_v10(&blob, &wrong).as_deref(), Some(&b"hello"[..]), "틀린 키");
    }
}
