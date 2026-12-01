//! A private per-installation CA; only its public certificate is exported.
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
};
pub struct LanIdentity {
    pub config: axum_server::tls_rustls::RustlsConfig,
    pub certificate_path: PathBuf,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredAuthority {
    certificate_pem: String,
    key_pem: String,
}
pub fn lan_addresses() -> Result<Vec<IpAddr>, String> {
    let mut addresses=if_addrs::get_if_addrs().map_err(|e|e.to_string())?.into_iter().map(|entry|entry.ip()).filter(|ip|matches!(ip,IpAddr::V4(ip) if ip.is_private() && !ip.is_loopback() && !ip.is_link_local())).collect::<Vec<_>>();
    addresses.sort();
    addresses.dedup();
    Ok(addresses)
}
pub async fn identity(directory: &Path, addresses: &[IpAddr]) -> Result<LanIdentity, String> {
    let directory = directory.to_owned();
    let addresses = addresses.to_vec();
    let (pem, key, certificate_path) =
        tokio::task::spawn_blocking(move || prepare(&directory, &addresses))
            .await
            .map_err(|e| e.to_string())??;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let config =
        axum_server::tls_rustls::RustlsConfig::from_pem(pem.into_bytes(), key.into_bytes())
            .await
            .map_err(|e| e.to_string())?;
    Ok(LanIdentity {
        config,
        certificate_path,
    })
}
fn prepare(directory: &Path, addresses: &[IpAddr]) -> Result<(String, String, PathBuf), String> {
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let certificate_path = directory.join("Nexa-LAN-CA.crt");
    let key_path = directory.join("lan-ca-key.pem");
    let authority_path = directory.join("lan-ca-identity.json");
    let persist = !authority_path.exists();
    #[cfg(windows)]
    let mut persist = persist;
    let (ca_pem, key) = if !persist {
        let stored: StoredAuthority =
            serde_json::from_slice(&std::fs::read(&authority_path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let stored = {
            let mut stored = stored;
            if let Some(encoded) = stored.key_pem.strip_prefix("dpapi:v1:") {
                stored.key_pem = windows_private_key::decode(encoded)?;
            } else {
                persist = true;
            }
            stored
        };
        (
            stored.certificate_pem,
            KeyPair::from_pem(&stored.key_pem).map_err(|e| e.to_string())?,
        )
    } else if certificate_path.exists() && key_path.exists() {
        (
            std::fs::read_to_string(&certificate_path).map_err(|e| e.to_string())?,
            KeyPair::from_pem(&std::fs::read_to_string(&key_path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?,
        )
    } else {
        let key = KeyPair::generate().map_err(|e| e.to_string())?;
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.name_constraints = Some(rcgen::NameConstraints {
            permitted_subtrees: vec![
                rcgen::GeneralSubtree::DnsName(
                    "localhost"
                        .try_into()
                        .map_err(|_| "Invalid local DNS name")?,
                ),
                rcgen::GeneralSubtree::IpAddress(rcgen::CidrSubnet::from_v4_prefix(
                    [127, 0, 0, 0],
                    8,
                )),
                rcgen::GeneralSubtree::IpAddress(rcgen::CidrSubnet::from_v4_prefix(
                    [10, 0, 0, 0],
                    8,
                )),
                rcgen::GeneralSubtree::IpAddress(rcgen::CidrSubnet::from_v4_prefix(
                    [172, 16, 0, 0],
                    12,
                )),
                rcgen::GeneralSubtree::IpAddress(rcgen::CidrSubnet::from_v4_prefix(
                    [192, 168, 0, 0],
                    16,
                )),
            ],
            excluded_subtrees: vec![],
        });
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        params
            .distinguished_name
            .push(DnType::CommonName, "Nexa private LAN certificate authority");
        params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(1);
        params.not_after = time::OffsetDateTime::now_utc() + time::Duration::days(3650);
        let pem = params.self_signed(&key).map_err(|e| e.to_string())?.pem();
        (pem, key)
    };
    if persist {
        let key_pem = key.serialize_pem();
        #[cfg(windows)]
        let key_pem = windows_private_key::encode(&key_pem)?;
        let encoded = serde_json::to_vec(&StoredAuthority {
            certificate_pem: ca_pem.clone(),
            key_pem,
        })
        .map_err(|e| e.to_string())?;
        let temporary = directory.join(format!(".lan-ca-{}.tmp", uuid::Uuid::new_v4()));
        let result = write_private(&temporary, &encoded)
            .and_then(|()| std::fs::rename(&temporary, &authority_path).map_err(|e| e.to_string()));
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result?;
    }
    if key_path.exists() {
        std::fs::remove_file(&key_path).map_err(|e| e.to_string())?;
    }
    // The exported certificate is recoverable; the complete private pair is published atomically.
    std::fs::write(&certificate_path, &ca_pem).map_err(|e| e.to_string())?;
    let issuer = Issuer::from_ca_cert_pem(&ca_pem, key).map_err(|e| e.to_string())?;
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let mut params = CertificateParams::new(
        addresses
            .iter()
            .map(ToString::to_string)
            .chain(["localhost".into(), "127.0.0.1".into()])
            .collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    params
        .distinguished_name
        .push(DnType::CommonName, "Nexa LAN");
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(1);
    params.not_after = time::OffsetDateTime::now_utc() + time::Duration::days(90);
    let certificate = params.signed_by(&key, &issuer).map_err(|e| e.to_string())?;
    Ok((
        format!("{}{}", certificate.pem(), ca_pem),
        key.serialize_pem(),
        certificate_path,
    ))
}

#[cfg(windows)]
mod windows_private_key {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };

    pub(super) fn encode(pem: &str) -> Result<String, String> {
        transform(pem.as_bytes(), true).map(|bytes| format!("dpapi:v1:{}", STANDARD.encode(bytes)))
    }

    pub(super) fn decode(encoded: &str) -> Result<String, String> {
        let encrypted = STANDARD
            .decode(encoded)
            .map_err(|_| "Invalid protected LAN identity")?;
        String::from_utf8(transform(&encrypted, false)?)
            .map_err(|_| "Invalid LAN identity data".into())
    }

    fn transform(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes
                .len()
                .try_into()
                .map_err(|_| "LAN identity too large")?,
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
                "Windows could not access the LAN identity: {}",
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
}
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn protects_existing_ca_without_changing_phone_trust() {
        let dir = tempfile::tempdir().unwrap();
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        let certificate = params.self_signed(&key).unwrap().pem();
        let identity = dir.path().join("lan-ca-identity.json");
        let plaintext = key.serialize_pem();
        std::fs::write(&identity, serde_json::to_vec(&StoredAuthority { certificate_pem: certificate.clone(), key_pem: plaintext.clone() }).unwrap()).unwrap();
        std::fs::write(dir.path().join("lan-ca-key.pem"), &plaintext).unwrap();
        for _ in 0..2 {
            prepare(dir.path(), &["127.0.0.1".parse().unwrap()]).unwrap();
            let stored: StoredAuthority = serde_json::from_slice(&std::fs::read(&identity).unwrap()).unwrap();
            assert!(stored.key_pem.starts_with("dpapi:v1:"));
            assert_eq!(std::fs::read_to_string(dir.path().join("Nexa-LAN-CA.crt")).unwrap(), certificate);
            assert!(!dir.path().join("lan-ca-key.pem").exists());
        }
    }
}
