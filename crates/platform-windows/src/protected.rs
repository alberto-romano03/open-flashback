//! Files that only this Windows user can decrypt.

use std::fs;
use std::io;
use std::path::Path;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::PCWSTR;

/// Replaces a file in one step, so it is never half written.
pub(crate) fn write(file: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let temp = file.with_extension("tmp");
    fs::write(&temp, content)?;
    fs::rename(temp, file)
}

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        // Our data is a few kilobytes at most.
        cbData: u32::try_from(data.len()).unwrap_or_default(),
        pbData: data.as_ptr().cast_mut(),
    }
}

/// Copies a result of Windows and releases it.
#[allow(unsafe_code)]
fn take(result: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if result.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: Windows returned a buffer of this length that now belongs to us.
    // It is copied, then released once.
    unsafe {
        let data = std::slice::from_raw_parts(result.pbData, result.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(result.pbData.cast())));
        data
    }
}

#[allow(unsafe_code)]
pub(crate) fn encrypt(plain: &[u8]) -> windows::core::Result<Vec<u8>> {
    let mut result = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input outlives the call, which only reads it.
    unsafe {
        CryptProtectData(
            &blob(plain),
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut result,
        )?;
    }
    Ok(take(result))
}

#[allow(unsafe_code)]
pub(crate) fn decrypt(encrypted: &[u8]) -> windows::core::Result<Vec<u8>> {
    let mut result = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input outlives the call, which only reads it.
    unsafe {
        CryptUnprotectData(
            &blob(encrypted),
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut result,
        )?;
    }
    Ok(take(result))
}
