//! Protect per-user secrets using the Windows account key.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

pub fn encode(secret: &str) -> Result<String, String> {
    transform(secret.as_bytes(), true).map(|bytes| format!("dpapi:v1:{}", STANDARD.encode(bytes)))
}

pub fn decode(encoded: &str) -> Result<String, String> {
    let encrypted = STANDARD
        .decode(encoded)
        .map_err(|_| "Invalid protected local secret")?;
    String::from_utf8(transform(&encrypted, false)?).map_err(|_| "Invalid local secret data".into())
}

fn transform(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| "local secret too large")?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI reads the input for this call and allocates the result with LocalAlloc.
    let success = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if success == 0 {
        return Err(format!(
            "Windows could not access the local secret: {}",
            std::io::Error::last_os_error()
        ));
    }
    // The successful DPAPI call owns a nonempty buffer until LocalFree.
    let result = unsafe {
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let bytes = data.to_vec();
        if !protect {
            data.fill(0);
        }
        LocalFree(output.pbData.cast());
        bytes
    };
    Ok(result)
}
