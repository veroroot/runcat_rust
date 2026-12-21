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
