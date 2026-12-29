//! One-time offers of standalone search and cloud speech accounts over a paired native link.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use crate::{
    app_settings::{AppConfig, WebSearchCustomProviderConfig, WebSearchCustomProviderPreset},
    crypto,
    error::CoreError,
};

fn invalid() -> CoreError {
    CoreError::InvalidInput("Invalid or expired service account selection".into())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ServiceAccount {
    Web {
        preset: WebSearchCustomProviderPreset,
        name: String,
        endpoint: String,
        key: String,
    },
    Dictation {
        provider: String,
        api_style: String,
        model: String,
        endpoint: String,
        key: String,
    },
    ReadAloud {
        provider: String,
        api_style: String,
        model: String,
        voice: String,
        endpoint: String,
        key: String,
    },
}

// Renderer-visible metadata. Credentials never enter this representation.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountLabel {
    pub id: String,
    kind: String,
    name: String,
    endpoint: String,
}

pub fn supports_dictation(style: &str) -> bool {
    matches!(
        style,
        "openai_transcription"
            | "dashscope_asr"
            | "dashscope_audio_asr"
            | "gemini_interactions_asr"
            | "elevenlabs_asr"
            | "meta_asr"
    )
}
pub fn supports_read_aloud(style: &str) -> bool {
    matches!(
        style,
        "openai_speech"
            | "deepgram_aura_speech"
            | "deepgram_flux_speech"
            | "elevenlabs_speech"
            | "mistral_speech"
            | "mistral_realtime_speech"
            | "minimax_speech"
            | "azure_speech"
            | "dashscope_speech"
            | "dashscope_audio_generation"
            | "gemini_interactions_speech"
    )
}

impl ServiceAccount {
    pub fn slot(&self) -> &str {
        match self {
            Self::Web { preset, .. } => preset.as_str(),
            Self::Dictation { .. } => "dictation",
            Self::ReadAloud { .. } => "readAloud",
        }
    }

    fn label(&self) -> Result<AccountLabel, CoreError> {
        let (kind, name, endpoint, key) = match self {
            Self::Web {
                name,
                endpoint,
                key,
                ..
            } => ("web", name.clone(), endpoint, key),
            Self::Dictation {
                provider,
                api_style,
                model,
                endpoint,
                key,
            } if supports_dictation(api_style) && valid_name(provider) && valid_name(model) => {
                ("dictation", format!("{provider} · {model}"), endpoint, key)
            }
            Self::ReadAloud {
                provider,
                api_style,
                model,
                voice,
                endpoint,
                key,
            } if supports_read_aloud(api_style)
                && valid_name(provider)
                && valid_name(model)
                && voice.len() <= 512
                && !voice.chars().any(char::is_control) =>
            {
                ("readAloud", format!("{provider} · {model}"), endpoint, key)
            }
            _ => return Err(invalid()),
        };
        if !valid_name(&name)
            || endpoint.len() > 8192
            || key.trim().is_empty()
            || key.len() > 65_536
            || crypto::is_encrypted(key)
            || key == "__NEXA_SAVED_KEY__"
        {
            return Err(invalid());
        }
        let url = url::Url::parse(endpoint).map_err(|_| invalid())?;
        if url.scheme() != "https"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid());
        }
        if url
            .host_str()
            .is_some_and(|host| host == "localhost" || host.ends_with(".localhost"))
            || match url.host() {
                Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
                Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
                _ => false,
            }
        {
            return Err(invalid());
        }
        let mut metadata = serde_json::to_value(self)?;
        metadata
            .as_object_mut()
            .expect("account object")
            .remove("key");
        let identity = serde_json::to_vec(&metadata)?;
        Ok(AccountLabel {
            id: blake3::hash(&identity).to_hex().to_string(),
            kind: kind.into(),
            name,
            endpoint: endpoint.clone(),
        })
    }
}

fn valid_name(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

fn local_accounts(config: &AppConfig) -> Vec<ServiceAccount> {
    let mut accounts: Vec<_> = config
        .web_search
        .custom_providers
        .iter()
        .filter(|p| p.connection_id.is_none())
        .filter_map(|p| {
            Some(ServiceAccount::Web {
                preset: p.preset,
                name: p.name.clone(),
                endpoint: p.effective_base_url()?,
                key: p.api_key.clone(),
            })
        })
        .collect();
    let stt = &config.speech_to_text;
    if stt.connection_id.is_none() {
        accounts.push(ServiceAccount::Dictation {
            provider: stt.provider.clone(),
            api_style: stt.api_style.clone(),
            model: stt.model.clone(),
            endpoint: stt.base_url.clone().unwrap_or_default(),
            key: stt.api_key.clone(),
        });
    }
    let tts = &config.text_to_speech;
    if tts.connection_id.is_none() {
        accounts.push(ServiceAccount::ReadAloud {
            provider: tts.provider.clone(),
            api_style: tts.api_style.clone(),
            model: tts.model.clone(),
            voice: tts.voice.clone(),
            endpoint: tts.base_url.clone().unwrap_or_default(),
            key: tts.api_key.clone(),
        });
    }
    accounts
}
pub fn available(config: &AppConfig) -> Vec<AccountLabel> {
    local_accounts(config)
        .iter()
        .filter_map(|account| account.label().ok())
        .collect()
}
fn valid_ids(ids: &[String]) -> bool {
    !ids.is_empty()
        && ids.len() <= 16
        && ids.iter().all(|id| id.len() <= 128)
        && ids.iter().collect::<HashSet<_>>().len() == ids.len()
}
pub fn selected(config: &AppConfig, ids: &[String]) -> Result<Vec<ServiceAccount>, CoreError> {
    if !valid_ids(ids) {
        return Err(invalid());
    }
    let accounts: Vec<_> = local_accounts(config)
        .into_iter()
        .filter(|a| a.label().is_ok_and(|l| ids.contains(&l.id)))
        .collect();
    if accounts.len() != ids.len() {
        return Err(invalid());
    }
    Ok(accounts)
}

fn validate(accounts: &[ServiceAccount]) -> Result<(), CoreError> {
    if accounts.is_empty() || accounts.len() > 16 {
        return Err(invalid());
    }
    let mut slots = HashSet::new();
    for account in accounts {
        account.label()?;
        if !slots.insert(account.slot()) {
            return Err(invalid());
        }
    }
    Ok(())
}
pub fn apply(config: &mut AppConfig, accounts: &[ServiceAccount]) -> Result<(), CoreError> {
    validate(accounts)?;
    for account in accounts {
        match account {
            ServiceAccount::Web {
                preset,
                name,
                endpoint,
                key,
            } => {
                let providers = &mut config.web_search.custom_providers;
                if let Some(target) = providers.iter_mut().find(|p| p.preset == *preset) {
                    target.connection_id = None;
                    target.name.clone_from(name);
                    target.base_url = Some(endpoint.clone());
                    target.api_key.clone_from(key);
                } else {
                    providers.push(WebSearchCustomProviderConfig {
                        connection_id: None,
                        id: preset.as_str().into(),
                        preset: *preset,
                        name: name.clone(),
                        enabled: false,
                        api_key: key.clone(),
                        base_url: Some(endpoint.clone()),
                        priority: 100,
                    });
                }
            }
            ServiceAccount::Dictation {
                provider,
                api_style,
                model,
                endpoint,
                key,
            } => {
                let target = &mut config.speech_to_text;
                target.connection_id = None;
                target.provider.clone_from(provider);
                target.api_style.clone_from(api_style);
                target.model.clone_from(model);
                target.base_url = Some(endpoint.clone());
                target.api_key.clone_from(key);
            }
            ServiceAccount::ReadAloud {
                provider,
                api_style,
                model,
                voice,
                endpoint,
                key,
            } => {
                let target = &mut config.text_to_speech;
                target.connection_id = None;
                target.provider.clone_from(provider);
                target.api_style.clone_from(api_style);
                target.model.clone_from(model);
                target.voice.clone_from(voice);
                target.base_url = Some(endpoint.clone());
                target.api_key.clone_from(key);
            }
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Offers {
    pub incoming: Vec<AccountLabel>,
    pub outgoing: Vec<AccountLabel>,
}
#[derive(Serialize)]
pub struct Review {
    pub local: Vec<AccountLabel>,
    #[serde(flatten)]
    pub offers: Offers,
}

struct Offer {
    owner: String,
    to_phone: bool,
    slot: String,
    label: AccountLabel,
    sealed: String,
    fingerprint: blake3::Hash,
    expires: Instant,
}
#[derive(Default)]
pub struct PendingOffers(Vec<Offer>);
impl PendingOffers {
    fn prune(&mut self) {
        let now = Instant::now();
        self.0.retain(|offer| offer.expires > now);
    }
    pub fn forget(&mut self, owner: &str) {
        self.0.retain(|offer| offer.owner != owner);
    }
    pub fn list(&mut self, owner: &str, phone: bool) -> Offers {
        self.prune();
        let mut result = Offers::default();
        for offer in self.0.iter().filter(|offer| offer.owner == owner) {
            if offer.to_phone == phone {
                result.incoming.push(offer.label.clone());
            } else {
                result.outgoing.push(offer.label.clone());
            }
        }
        result
    }
    pub fn offer(
        &mut self,
        owner: &str,
        to_phone: bool,
        accounts: &[ServiceAccount],
    ) -> Result<(), CoreError> {
        validate(accounts)?;
        self.prune();
        let mut staged = Vec::new();
        for account in accounts {
            let mut label = account.label()?;
            let json = serde_json::to_string(account)?;
            let fingerprint = blake3::hash(json.as_bytes());
            label.id = self
                .0
                .iter()
                .find(|old| {
                    old.owner == owner && old.to_phone == to_phone && old.fingerprint == fingerprint
                })
                .map(|old| old.label.id.clone())
                .unwrap_or_else(|| format!("{}/{}", uuid::Uuid::new_v4(), label.id));
            let sealed = crypto::encrypt_api_key(&json)?;
            staged.push(Offer {
                owner: owner.into(),
                to_phone,
                slot: account.slot().into(),
                label,
                sealed,
                fingerprint,
                expires: Instant::now() + Duration::from_secs(600),
            });
        }
        self.0.retain(|old| {
            old.owner != owner
                || old.to_phone != to_phone
                || !staged.iter().any(|new| new.slot == old.slot)
        });
        self.0.extend(staged);
        Ok(())
    }
    pub fn read(
        &mut self,
        owner: &str,
        to_phone: bool,
        ids: &[String],
    ) -> Result<Vec<ServiceAccount>, CoreError> {
        self.prune();
        if !valid_ids(ids) {
            return Err(invalid());
        }
        ids.iter()
            .map(|id| {
                let offer = self
                    .0
                    .iter()
                    .find(|offer| {
                        offer.owner == owner && offer.to_phone == to_phone && offer.label.id == *id
                    })
                    .ok_or_else(invalid)?;
                Ok(serde_json::from_str(&crypto::decrypt_api_key(
                    &offer.sealed,
                )?)?)
            })
            .collect()
    }
    pub fn dismiss(&mut self, owner: &str, ids: &[String]) -> Result<(), CoreError> {
        if !valid_ids(ids) {
            return Err(invalid());
        }
        self.0
            .retain(|offer| offer.owner != owner || !ids.contains(&offer.label.id));
        Ok(())
    }
}

pub fn verify_received(ids: &[String], accounts: &[ServiceAccount]) -> Result<(), CoreError> {
    validate(accounts)?;
    if !valid_ids(ids) || ids.len() != accounts.len() {
        return Err(invalid());
    }
    for (id, account) in ids.iter().zip(accounts) {
        let (offer, metadata) = id.split_once('/').ok_or_else(invalid)?;
        if uuid::Uuid::parse_str(offer).is_err() || metadata != account.label()?.id {
            return Err(invalid());
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum CredentialRequest {
    List,
    Offer { accounts: Vec<ServiceAccount> },
    Read { ids: Vec<String> },
    Dismiss { ids: Vec<String> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    fn configured() -> AppConfig {
        let mut config = AppConfig::default();
        for provider in &mut config.web_search.custom_providers {
            provider.api_key = format!("fixture-{}", provider.id);
            if provider.preset == WebSearchCustomProviderPreset::Deepseek {
                provider.connection_id = Some("bound account".into());
            }
        }
        let input = &mut config.speech_to_text;
        input.api_key = "fixture-dictation".into();
        input.api_style = "openai_transcription".into();
        input.provider = "open_ai".into();
        input.model = "transcribe".into();
        input.base_url = Some("https://speech.example/v1".into());
        input.executable_path = Some("private-speech-program".into());
        let output = &mut config.text_to_speech;
        output.api_key = "fixture-speech".into();
        output.api_style = "openai_speech".into();
        output.provider = "open_ai".into();
        output.model = "tts".into();
        output.base_url = Some("https://speech.example/v1".into());
        output.voice = "alloy".into();
        output.auto_speak_final_answers = true;
        config
    }
    #[test]
    fn reviewed_accounts_only_cross_the_approved_peer_and_direction() {
        let source = configured();
        let labels = available(&source);
        let metadata = serde_json::to_string(&labels).unwrap();
        assert!(
            !metadata.contains("fixture-")
                && !metadata.contains("private-speech-program")
                && !metadata.contains("DeepSeek")
        );
        assert!(selected(&source, &[]).is_err());
        let ids = labels
            .iter()
            .filter(|l| l.kind != "web" || l.name == "Brave Search API")
            .map(|l| l.id.clone())
            .collect::<Vec<_>>();
        let records = selected(&source, &ids).unwrap();
        assert_eq!(records.len(), 3);
        let mut offers = PendingOffers::default();
        assert!(offers.list("phone", true).incoming.is_empty());
        for to_phone in [true, false] {
            offers.offer("phone", to_phone, &records).unwrap();
            let selections = offers
                .list("phone", to_phone)
                .incoming
                .into_iter()
                .map(|l| l.id)
                .collect::<Vec<_>>();
            assert!(offers.list("second-phone", to_phone).incoming.is_empty());
            assert!(offers.read("second-phone", to_phone, &selections).is_err());
            assert!(offers.read("phone", !to_phone, &selections).is_err());
            let approved = offers.read("phone", to_phone, &selections).unwrap();
            verify_received(&selections, &approved).unwrap();
            let stale = selections.iter().rev().cloned().collect::<Vec<_>>();
            assert!(verify_received(&stale, &approved).is_err());
            let target = Database::open_memory().unwrap();
            let mut destination = AppConfig::default();
            destination.text_to_speech.auto_speak_final_answers = false;
            destination.speech_to_text.language = Some("fr".into());
            destination.speech_to_text.executable_path = Some("on-this-phone".into());
            target.save_app_config(&destination).unwrap();
            target
                .import_service_accounts("peer", &selections, &approved)
                .unwrap();
            target
                .import_service_accounts("peer", &selections, &approved)
                .unwrap();
            let config = target.load_app_config().unwrap();
            assert_eq!(config.speech_to_text.api_key, "fixture-dictation");
            assert_eq!(config.text_to_speech.api_key, "fixture-speech");
            assert!(!config.text_to_speech.auto_speak_final_answers);
            assert_eq!(config.speech_to_text.language.as_deref(), Some("fr"));
            assert_eq!(
                config.speech_to_text.executable_path.as_deref(),
                Some("on-this-phone")
            );
            assert_eq!(
                config
                    .web_search
                    .custom_providers
                    .iter()
                    .filter(|p| !p.api_key.is_empty())
                    .count(),
                1
            );
            let raw: String = target
                .conn()
                .query_row(
                    "SELECT value FROM app_config WHERE value LIKE '%webSearch%'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(!raw.contains("fixture-"));
            assert!(raw.contains("enc:v"));
            let mut edited = target.load_app_config().unwrap();
            edited.speech_to_text.api_key = "locally-rotated".into();
            target.save_app_config(&edited).unwrap();
            target
                .import_service_accounts("peer", &selections, &approved)
                .unwrap();
            assert_eq!(
                target.load_app_config().unwrap().speech_to_text.api_key,
                "locally-rotated"
            );
            offers.dismiss("phone", &selections).unwrap();
            assert!(offers.read("phone", to_phone, &selections).is_err());
        }
        offers.offer("phone", true, &records).unwrap();
        let old = offers.list("phone", true).incoming[0].id.clone();
        offers.offer("phone", true, &records).unwrap();
        assert!(offers
            .read("phone", true, std::slice::from_ref(&old))
            .is_ok());
        let mut changed = records.clone();
        if let ServiceAccount::Web { key, .. } = &mut changed[0] {
            *key = "rotated-key".into();
        }
        offers.offer("phone", true, &changed).unwrap();
        assert!(offers.read("phone", true, &[old]).is_err());
        offers.0[0].expires = Instant::now();
        assert_eq!(offers.list("phone", true).incoming.len(), 2);
        offers.forget("phone");
        assert!(offers.list("phone", true).incoming.is_empty());
    }
    #[test]
    fn invalid_or_bound_routes_never_export_local_settings_or_keys() {
        let mut source = configured();
        source.speech_to_text.connection_id = Some("bound".into());
        let output = &mut source.text_to_speech;
        output.api_style = "sherpa_onnx".into();
        for provider in &mut source.web_search.custom_providers {
            provider.base_url = Some("https://user:password@bad.example/?token=private".into());
        }
        assert!(available(&source).is_empty());
        let mut records = local_accounts(&configured());
        records.retain(|a| a.label().is_ok());
        let mut poisoned = records.clone();
        if let Some(ServiceAccount::Web { key, .. }) = poisoned.first_mut() {
            *key = "__NEXA_SAVED_KEY__".into();
        }
        let mut destination = AppConfig::default();
        assert!(apply(&mut destination, &poisoned).is_err());
        assert!(destination.speech_to_text.api_key.is_empty());
        let mut pending = PendingOffers::default();
        assert!(pending.offer("phone", true, &poisoned).is_err());
        assert!(pending.list("phone", true).incoming.is_empty());
    }
}
