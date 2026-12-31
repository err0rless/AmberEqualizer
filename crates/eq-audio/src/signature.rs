//! Tells whether something from the internet is what its author has published.

use std::io;

use windows::Win32::Foundation::STATUS_INVALID_SIGNATURE;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
    BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptHash, BCryptImportKeyPair,
    BCryptVerifySignature,
};
use windows::core::Owned;

pub fn sha256(content: &[u8]) -> io::Result<[u8; 32]> {
    let mut hash = [0; 32];
    // SAFETY: plain call, the handle is a constant of Windows.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, content, &mut hash) }.ok()?;
    Ok(hash)
}

/// Whether the owner of the key has signed the text, with ECDSA on the curve P-256 and
/// SHA-256. The key is the point X, Y and the signature the numbers R, S.
pub fn is_signed(text: &[u8], signature: &[u8; 64], key: &[u8; 64]) -> io::Result<bool> {
    // A `BCRYPT_ECCKEY_BLOB` with the point behind it.
    let mut blob = [BCRYPT_ECDSA_PUBLIC_P256_MAGIC, 32]
        .map(u32::to_le_bytes)
        .concat();
    blob.extend(key);
    let hash = sha256(text)?;
    // SAFETY: the handle of the key is ours and lives until the end, and the other one is a
    // constant of Windows.
    let status = unsafe {
        let mut key = Owned::<BCRYPT_KEY_HANDLE>::default();
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            None,
            BCRYPT_ECCPUBLIC_BLOB,
            &mut *key,
            &blob,
            0,
        )
        .ok()?;
        BCryptVerifySignature(*key, None, &hash, signature, BCRYPT_FLAGS(0))
    };
    if status == STATUS_INVALID_SIGNATURE {
        return Ok(false);
    }
    status.ok()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> [u8; 64] {
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    }

    /// Made by `scripts/sign-release.sh` with a key that is gone.
    #[test]
    fn only_the_signed_text_is_accepted() {
        const TEXT: &[u8] =
            b"AmberEQ v7\n2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\n";
        let key = bytes(
            "4b021d238b9eaa06ceea56341fa93d5ca249fa1d9c9950209da7ca8de375d022\
             269cef4d6b16bf17b34f05fea11fee781998358bf2419fb3c31522a097ca67f8",
        );
        let signature = bytes(
            "ac87c874a93daab09fa7c3960bdca81d967c253945138255346d2afae1d120e3\
             0d324ddbdd65154838afee3e399b99dfc0d9924a0a152571f4badd72df47bde4",
        );
        assert!(is_signed(TEXT, &signature, &key).unwrap());
        let other = String::from_utf8_lossy(TEXT).replace("v7", "v8");
        assert!(!is_signed(other.as_bytes(), &signature, &key).unwrap());
        let mut wrong = signature;
        wrong[40] ^= 1;
        assert!(!is_signed(TEXT, &wrong, &key).unwrap());
        assert!(!is_signed(TEXT, &[0; 64], &key).unwrap_or(false));
        // This is no point of the curve.
        let mut other = key;
        other[0] ^= 1;
        assert!(!is_signed(TEXT, &signature, &other).unwrap_or(false));
    }
}
