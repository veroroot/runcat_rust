//! Windows 데이터 보호 · 복호화 (Claude Desktop 토큰을 읽을 때만 쓴다).
//!
//! Chromium 계열 앱(Electron)은 민감한 값을 "v10" + 12바이트 nonce + 암호문 + 16바이트 태그 로
//! AES-256-GCM 암호화해 저장하고, 그 AES 키는 `Local State` 에 DPAPI 로 한 번 더 싸서 둔다.
//! 여기서는 **복호화만** 한다 (쓰기·갱신 없음).

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptDecrypt, BCryptDestroyKey, BCryptGenerateSymmetricKey,
    BCryptOpenAlgorithmProvider, BCryptSetProperty, CryptUnprotectData, BCRYPT_AES_ALGORITHM,
    BCRYPT_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_CHAINING_MODE, BCRYPT_KEY_HANDLE,
    CRYPT_INTEGER_BLOB,
};

/// MS 문서의 BCRYPT_INIT_AUTH_MODE_INFO_VERSION
const AUTH_MODE_INFO_VERSION: u32 = 1;

/// DPAPI 로 싸인 바이트를 현재 사용자 권한으로 푼다. 실패하면 None.
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: 입력 blob 은 data 를 가리키고, 출력 blob 은 성공 시 LocalFree 로 해제한다.
    unsafe {
        let in_blob = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        if CryptUnprotectData(&in_blob, null_mut(), null(), null(), null(), 0, &mut out) == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(bytes)
    }
}

/// AES-256-GCM 복호화. 태그가 맞지 않으면 None.
pub fn aes_gcm_decrypt(key: &[u8], nonce: &[u8], ciphertext: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    if key.len() != 32 {
        return None;
    }
    // SAFETY: 모든 포인터는 이 함수 안의 버퍼를 가리키고, 핸들은 끝에서 반드시 닫는다.
    unsafe {
        let mut alg: BCRYPT_ALG_HANDLE = null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, null(), 0) != 0 {
            return None;
        }
        let result = (|| {
            // 체이닝 모드를 GCM 으로 설정 (널 종료 UTF-16 문자열, 길이는 바이트 단위).
            let gcm: Vec<u16> = "ChainingModeGCM\0".encode_utf16().collect();
            if BCryptSetProperty(alg, BCRYPT_CHAINING_MODE, gcm.as_ptr().cast(), (gcm.len() * 2) as u32, 0) != 0 {
                return None;
            }
            let mut hkey: BCRYPT_KEY_HANDLE = null_mut();
            if BCryptGenerateSymmetricKey(alg, &mut hkey, null_mut(), 0, key.as_ptr(), key.len() as u32, 0) != 0 {
                return None;
            }
            let mut info: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO = std::mem::zeroed();
            info.cbSize = core::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32;
            info.dwInfoVersion = AUTH_MODE_INFO_VERSION;
            info.pbNonce = nonce.as_ptr() as *mut u8;
            info.cbNonce = nonce.len() as u32;
            info.pbTag = tag.as_ptr() as *mut u8;
            info.cbTag = tag.len() as u32;

            let mut out = vec![0u8; ciphertext.len()];
            let mut out_len = 0u32;
            let st = BCryptDecrypt(
                hkey,
                ciphertext.as_ptr(),
                ciphertext.len() as u32,
                (&info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(),
                null_mut(),
                0,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut out_len,
                0,
            );
            BCryptDestroyKey(hkey);
            if st != 0 {
                return None;
            }
            out.truncate(out_len as usize);
            Some(out)
        })();
        BCryptCloseAlgorithmProvider(alg, 0);
        result
    }
}

/// Chromium 스타일 "v10" blob (nonce|암호문|태그) 을 주어진 AES 키로 푼다.
pub fn decrypt_v10(blob: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    // "v10" 접두어 3바이트 + nonce 12바이트 + 암호문 + 태그 16바이트
    const PREFIX: &[u8] = b"v10";
    const NONCE: usize = 12;
    const TAG: usize = 16;
    let rest = blob.strip_prefix(PREFIX)?;
    if rest.len() < NONCE + TAG {
        return None;
    }
    let (nonce, body) = rest.split_at(NONCE);
    let (ciphertext, tag) = body.split_at(body.len() - TAG);
    aes_gcm_decrypt(key, nonce, ciphertext, tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    // AES-256-GCM 표준 시험 벡터 (McGrew–Viega GCM 사양 Test Case 14, 15)
    const K15: &str = "feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308";
    const N15: &str = "cafebabefacedbaddecaf888";
    const P15: &str = "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
                       1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255";
    const C15: &str = "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
                       8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662898015ad";
    const T15: &str = "b094dac5d93471bdec1a502270e3cc6c";

    #[test]
    fn gcm_standard_vectors() {
        let zero = [0u8; 32];
        let c14 = hex("cea7403d4d606b6e074ec5d3baf39d18");
        let t14 = hex("d0d1c8a799996bf0265b98b5d48ab919");
        assert_eq!(aes_gcm_decrypt(&zero, &[0u8; 12], &c14, &t14).unwrap(), [0u8; 16]);

        let plain = aes_gcm_decrypt(&hex(K15), &hex(N15), &hex(C15), &hex(T15)).unwrap();
        assert_eq!(plain, hex(P15));
    }

    #[test]
    fn gcm_rejects_tampering() {
        let mut tag = hex(T15);
        tag[0] ^= 1;
        assert!(aes_gcm_decrypt(&hex(K15), &hex(N15), &hex(C15), &tag).is_none());
        let mut ct = hex(C15);
        ct[5] ^= 0x80;
        assert!(aes_gcm_decrypt(&hex(K15), &hex(N15), &ct, &hex(T15)).is_none());
        assert!(aes_gcm_decrypt(&[0u8; 16], &hex(N15), &hex(C15), &hex(T15)).is_none(), "AES-256 키만 받는다");
    }

    #[test]
    fn v10_blob_framing() {
        let mut blob = b"v10".to_vec();
        blob.extend(hex(N15));
        blob.extend(hex(C15));
        blob.extend(hex(T15));
        assert_eq!(decrypt_v10(&blob, &hex(K15)).unwrap(), hex(P15));

        let mut v11 = blob.clone();
        v11[2] = b'1';
        assert!(decrypt_v10(&v11, &hex(K15)).is_none(), "다른 접두어");
        assert!(decrypt_v10(&blob[..3 + 12 + 15], &hex(K15)).is_none(), "너무 짧음");
    }

    #[test]
    fn dpapi_round_trip() {
        use windows_sys::Win32::Security::Cryptography::CryptProtectData;
        let secret = b"traypaws dpapi test";
        // SAFETY: 입력은 secret, 출력 blob 은 LocalFree 로 해제한다.
        let wrapped = unsafe {
            let input = CRYPT_INTEGER_BLOB { cbData: secret.len() as u32, pbData: secret.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
            assert_ne!(CryptProtectData(&input, null(), null(), null(), null(), 0, &mut out), 0);
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData.cast());
            v
        };
        assert_ne!(wrapped.as_slice(), secret.as_slice());
        assert_eq!(unprotect(&wrapped).unwrap(), secret);
        assert!(unprotect(b"not a dpapi blob").is_none());
    }
}
