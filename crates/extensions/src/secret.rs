//! Encryption for secret settings with the Windows account's own key (DPAPI).
//!
//! It keeps a token unreadable in a copied or backed-up database. It does not
//! hide it from other programs run by the same user.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

/// `None` if Windows refuses. `context` has to be the same when decrypting, so a
/// value cannot be moved to another extension's row and read there.
pub fn encrypt(plain: &[u8], context: &str) -> Option<Vec<u8>> {
    let (input, entropy) = (blob(plain)?, blob(context.as_bytes())?);
    // SAFETY: both inputs outlive the call, and `take` owns what it returns.
    unsafe {
        take(|out| {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                out,
            )
        })
    }
}

/// `None` when it was encrypted by another account, on another computer, or for
/// another `context`.
pub fn decrypt(secret: &[u8], context: &str) -> Option<Vec<u8>> {
    let (input, entropy) = (blob(secret)?, blob(context.as_bytes())?);
    // SAFETY: as in `encrypt`.
    unsafe {
        take(|out| {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                out,
            )
        })
    }
}

/// Windows does not write through this pointer, although its type would allow it.
fn blob(data: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
    Some(CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into().ok()?,
        pbData: data.as_ptr().cast_mut(),
    })
}

/// Copy the buffer Windows allocates, then free it.
///
/// # Safety
/// When `call` returns non-zero, it must have set a valid `LocalAlloc` buffer.
unsafe fn take(call: impl FnOnce(*mut CRYPT_INTEGER_BLOB) -> i32) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    if call(&mut out) == 0 || out.pbData.is_null() {
        return None;
    }
    let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
    LocalFree(out.pbData.cast());
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_context_can_read_it() {
        let secret = encrypt(b"my token", "demo/token").unwrap();
        assert!(!secret.windows(8).any(|w| w == b"my token"));
        assert_eq!(decrypt(&secret, "demo/token").unwrap(), b"my token");
        assert_eq!(decrypt(&secret, "other/token"), None);
        assert_eq!(decrypt(&secret[1..], "demo/token"), None);
        assert_eq!(decrypt(b"", "demo/token"), None);
    }
}
