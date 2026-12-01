use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

const PAIR_LIFETIME: Duration = Duration::from_secs(180);
const MAX_PAIR_ATTEMPTS: u8 = 5;
const MAX_DEVICES: usize = 12;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct StoredDevice {
    device: Device,
    token_hash: String,
}
#[derive(Serialize, Deserialize)]
struct StoredAuth {
    server_id: String,
    devices: Vec<StoredDevice>,
}
struct PairChallenge {
    workspace_allowed: bool,
    link_hash: blake3::Hash,
    code_hash: blake3::Hash,
    expires: Instant,
    attempts: u8,
    issued: Option<(String, PairedDevice)>,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    pub device: Device,
    pub token: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub code: String,
    #[serde(skip)]
    pub link_key: String,
    pub expires_at: String,
}

pub struct AuthStore {
    path: PathBuf,
    stored: StoredAuth,
    challenge: Option<PairChallenge>,
}
impl AuthStore {
    pub fn open(directory: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(directory)
            .map_err(|_| "Unable to create remote settings directory")?;
        let path = directory.join("devices.json");
        let (stored, needs_persist) = match std::fs::read_to_string(&path) {
            Ok(data) => {
                if data.len() > 128 * 1024 {
                    return Err("Remote device registry is too large".into());
                }
                #[cfg(windows)]
                let (data, migrate) = match data.strip_prefix("dpapi:v1:") {
                    Some(encoded) => (crate::windows_secret::decode(encoded)?, false),
                    None => (data, true),
                };
                #[cfg(not(windows))]
                let migrate = false;
                (
                    serde_json::from_str(&data).map_err(|_| "Remote device registry is invalid")?,
                    migrate,
                )
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (
                StoredAuth {
                    server_id: uuid::Uuid::new_v4().to_string(),
                    devices: vec![],
                },
                true,
            ),
            Err(_) => return Err("Unable to read remote device registry".into()),
        };
        let store = Self {
            path,
            stored,
            challenge: None,
        };
        if needs_persist {
            store.persist()?;
        }
        Ok(store)
    }
    pub fn server_id(&self) -> &str {
        &self.stored.server_id
    }
    pub fn devices(&self) -> Vec<Device> {
        self.stored
            .devices
            .iter()
            .map(|entry| entry.device.clone())
            .collect()
    }
    pub fn pairing_device_id(&self) -> Option<String> {
        self.challenge
            .as_ref()
            .and_then(|challenge| challenge.issued.as_ref())
            .map(|(_, paired)| paired.device.id.clone())
    }
    fn persist(&self) -> Result<(), String> {
        let data = serde_json::to_string(&self.stored)
            .map_err(|_| "Unable to encode remote device registry")?;
        #[cfg(windows)]
        let data = crate::windows_secret::encode(&data)?;
        let temp = self
            .path
            .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = crate::tls::write_private(&temp, data.as_bytes()).and_then(|()| {
            std::fs::rename(&temp, &self.path)
                .map_err(|_| "Unable to replace remote device registry".into())
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        result
    }
    pub fn rotate_pairing(&mut self) -> PairingCode {
        self.rotate_pairing_with_workspace(false)
    }
    pub fn rotate_pairing_with_workspace(&mut self, workspace_allowed: bool) -> PairingCode {
        let random = uuid::Uuid::new_v4();
        let number = u32::from_le_bytes(random.as_bytes()[..4].try_into().unwrap()) % 1_000_000;
        let code = format!("{number:06}");
        let link_key = uuid::Uuid::new_v4().simple().to_string();
        self.challenge = Some(PairChallenge {
            workspace_allowed,
            link_hash: blake3::hash(link_key.as_bytes()),
            code_hash: blake3::hash(code.as_bytes()),
            expires: Instant::now() + PAIR_LIFETIME,
            attempts: 0,
            issued: None,
        });
        PairingCode {
            code,
            link_key,
            expires_at: (chrono::Utc::now() + chrono::Duration::seconds(180)).to_rfc3339(),
        }
    }
    pub fn pair(&mut self, code: &str, name: &str, nonce: &str) -> Result<PairedDevice, String> {
        self.pair_with_capabilities(code, name, nonce, &[])
    }
    pub fn pair_with_capabilities(
        &mut self,
        code: &str,
        name: &str,
        nonce: &str,
        capabilities: &[String],
    ) -> Result<PairedDevice, String> {
        self.pair_from_link(code, name, nonce, capabilities, None)
    }
    pub(crate) fn pair_from_link(
        &mut self,
        code: &str,
        name: &str,
        nonce: &str,
        capabilities: &[String],
        link_key: Option<&str>,
    ) -> Result<PairedDevice, String> {
        if capabilities.len() > 2
            || capabilities.iter().any(|capability| {
                !matches!(
                    capability.as_str(),
                    crate::MODEL_CONNECTION_SYNC_CAPABILITY | crate::WORKSPACE_CAPABILITY
                )
            })
        {
            return Err("Unsupported device capability".into());
        }
        if name.trim().is_empty()
            || name.chars().count() > 80
            || uuid::Uuid::parse_str(nonce).is_err()
        {
            return Err("Invalid device name or pairing request".into());
        }
        let challenge = self
            .challenge
            .as_mut()
            .ok_or("Generate a new pairing code on the desktop")?;
        let from_link = match link_key {
            None => false,
            Some(key)
                if key.len() == 32
                    && bool::from(
                        challenge
                            .link_hash
                            .as_bytes()
                            .ct_eq(blake3::hash(key.as_bytes()).as_bytes()),
                    ) =>
            {
                true
            }
            Some(_) => return Err("Invalid pairing link".into()),
        };
        if Instant::now() > challenge.expires
            || (!from_link && challenge.attempts >= MAX_PAIR_ATTEMPTS)
        {
            return Err(
                "Pairing code expired or locked; generate a new code on the desktop".into(),
            );
        }
        if code.len() != 6
            || !bool::from(
                challenge
                    .code_hash
                    .as_bytes()
                    .ct_eq(blake3::hash(code.as_bytes()).as_bytes()),
            )
        {
            if !from_link {
                challenge.attempts += 1;
            }
            return Err("Incorrect pairing code".into());
        }
        if let Some((previous_nonce, paired)) = &challenge.issued {
            return if previous_nonce == nonce {
                Ok(paired.clone())
            } else {
                Err("This pairing code has already been used".into())
            };
        }
        if capabilities
            .iter()
            .any(|c| c == crate::WORKSPACE_CAPABILITY)
            && !challenge.workspace_allowed
        {
            return Err("Enable workspace sharing for a new pairing code on the desktop.".into());
        }
        if self.stored.devices.len() >= MAX_DEVICES {
            return Err("Remove an unused paired device before adding another".into());
        }
        let device = Device {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.trim().into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            capabilities: capabilities.to_vec(),
        };
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let paired = PairedDevice {
            device: device.clone(),
            token: token.clone(),
        };
        self.stored.devices.push(StoredDevice {
            device,
            token_hash: blake3::hash(token.as_bytes()).to_hex().to_string(),
        });
        if let Err(error) = self.persist() {
            self.stored.devices.pop();
            return Err(error);
        }
        self.challenge.as_mut().unwrap().issued = Some((nonce.into(), paired.clone()));
        Ok(paired)
    }
    pub fn authenticate(&self, token: &str) -> Option<Device> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let hash = blake3::hash(token.as_bytes()).to_hex();
        self.stored
            .devices
            .iter()
            .find(|entry| bool::from(entry.token_hash.as_bytes().ct_eq(hash.as_bytes())))
            .map(|entry| entry.device.clone())
    }
    pub fn has_device(&self, id: &str) -> bool {
        self.stored
            .devices
            .iter()
            .any(|entry| entry.device.id == id)
    }
    pub fn revoke(&mut self, id: &str) -> Result<(), String> {
        let previous = self.stored.devices.clone();
        self.stored.devices.retain(|entry| entry.device.id != id);
        if let Err(error) = self.persist() {
            self.stored.devices = previous;
            return Err(error);
        }
        self.challenge = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capability_grants_require_a_new_pairing_and_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = AuthStore::open(dir.path()).unwrap();
        let code = store.rotate_pairing().code;
        let nonce = uuid::Uuid::new_v4().to_string();
        let old = store.pair(&code, "Browser", &nonce).unwrap();
        let capabilities = vec![crate::MODEL_CONNECTION_SYNC_CAPABILITY.to_string()];
        let retried = store
            .pair_with_capabilities(&code, "Phone", &nonce, &capabilities)
            .unwrap();
        assert_eq!(old.token, retried.token);
        assert!(retried.device.capabilities.is_empty());
        let code = store.rotate_pairing().code;
        let native = store
            .pair_with_capabilities(
                &code,
                "Phone",
                &uuid::Uuid::new_v4().to_string(),
                &capabilities,
            )
            .unwrap();
        assert_eq!(
            AuthStore::open(dir.path())
                .unwrap()
                .authenticate(&native.token)
                .unwrap()
                .capabilities,
            capabilities
        );
        let legacy: Device = serde_json::from_value(
            serde_json::json!({"id":"old", "name":"Browser", "createdAt":"2026-01-01"}),
        )
        .unwrap();
        assert!(legacy.capabilities.is_empty());
    }
    #[test]
    fn workspace_requires_desktop_and_phone_grants() {
        let dir = tempfile::tempdir().unwrap();
        let mut auth = AuthStore::open(dir.path()).unwrap();
        let requested = vec![crate::WORKSPACE_CAPABILITY.to_string()];
        let code = auth.rotate_pairing().code;
        assert!(auth
            .pair_with_capabilities(&code, "A", &uuid::Uuid::new_v4().to_string(), &requested)
            .is_err());
        let code = auth.rotate_pairing_with_workspace(true).code;
        let ordinary = auth
            .pair(&code, "B", &uuid::Uuid::new_v4().to_string())
            .unwrap();
        assert!(ordinary.device.capabilities.is_empty());
        let code = auth.rotate_pairing_with_workspace(true).code;
        let shared = auth
            .pair_with_capabilities(&code, "A", &uuid::Uuid::new_v4().to_string(), &requested)
            .unwrap();
        assert_eq!(
            auth.authenticate(&shared.token).unwrap().capabilities,
            requested
        );
    }
    #[test]
    fn pairing_is_one_time_idempotent_revocable_and_never_persists_raw_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = AuthStore::open(dir.path()).unwrap();
        let code = store.rotate_pairing().code;
        let nonce = uuid::Uuid::new_v4().to_string();
        let paired = store.pair(&code, "Phone", &nonce).unwrap();
        assert_eq!(
            store.pair(&code, "Phone", &nonce).unwrap().token,
            paired.token
        );
        assert!(store
            .pair(&code, "Other", &uuid::Uuid::new_v4().to_string())
            .is_err());
        assert!(!std::fs::read_to_string(dir.path().join("devices.json"))
            .unwrap()
            .contains(&paired.token));
        let mut reopened = AuthStore::open(dir.path()).unwrap();
        assert!(reopened.authenticate(&paired.token).is_some());
        reopened.revoke(&paired.device.id).unwrap();
        assert!(reopened.authenticate(&paired.token).is_none());
        assert!(AuthStore::open(dir.path())
            .unwrap()
            .authenticate(&paired.token)
            .is_none());
    }
    #[test]
    fn incorrect_codes_lock_and_expired_codes_cannot_pair() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = AuthStore::open(dir.path()).unwrap();
        let link = store.rotate_pairing();
        let code = link.code;
        let nonce = uuid::Uuid::new_v4().to_string();
        let incorrect = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..5 {
            assert!(store.pair(incorrect, "Phone", &nonce).is_err());
        }
        assert!(store.pair(&code, "Phone", &nonce).is_err());
        assert!(store
            .pair_from_link(&code, "Phone", &nonce, &[], Some(&link.link_key))
            .is_ok());
        let code = store.rotate_pairing().code;
        store.challenge.as_mut().unwrap().expires = Instant::now() - Duration::from_secs(1);
        assert!(store.pair(&code, "Phone", &nonce).is_err());
    }
}
