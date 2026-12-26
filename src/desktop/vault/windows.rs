//! Protect the random workspace key with the signed-in Windows user's DPAPI.
use super::UNAVAILABLE;
use crate::store::Result;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};
use zeroize::{Zeroize, Zeroizing};

pub(super) fn key(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    let source = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(|_| UNAVAILABLE)?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI reads source during this call and allocates the result with LocalAlloc.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &source,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &source,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(UNAVAILABLE.into());
    }
    // The returned allocation belongs to this function. Wipe it before freeing it.
    let bytes = unsafe { std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
    let owned = Zeroizing::new(bytes.to_vec());
    bytes.zeroize();
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(owned)
}

#[test]
fn account_key_round_trip_and_invalid_input() {
    let bytes = [41; 32];
    let protected = key(&bytes, true).unwrap();
    assert_ne!(protected.as_slice(), bytes);
    assert_eq!(key(&protected, false).unwrap().as_slice(), bytes);
    assert!(key(&[], false).is_err());
}
