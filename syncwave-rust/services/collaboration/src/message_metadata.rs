//! Versioned message send metadata and request fingerprinting.
//!
//! Version 1 is the historical `SHA-256(content_type NUL content)` formula
//! used by already-persisted messages. Version 2 covers content plus every
//! client metadata field that can change delivery semantics. The internal
//! event still carries the effective server metadata plus the raw client
//! flags, so downstream stages can recompute and validate the v2 fingerprint.
//!
//! See `docs/engineering/openim-message-fingerprint-v2-contract.md`.

use crate::message_options::{ClientMessageFlags, MessageOptions};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use syncwave_platform::id::SnowflakeId;

pub const REQUEST_FINGERPRINT_VERSION_V1: u8 = 1;
pub const REQUEST_FINGERPRINT_VERSION_V2: u8 = 2;
pub const DEFAULT_CLIENT_FORMAT_VERSION: i32 = 1;
pub const MAX_AT_USER_IDS: usize = 1000;
pub const MAX_ATTACHED_INFO_BYTES: usize = 4096;
pub const MAX_EX_BYTES: usize = 4096;
pub const MAX_OFFLINE_PUSH_TITLE_BYTES: usize = 256;
pub const MAX_OFFLINE_PUSH_DESC_BYTES: usize = 2048;
pub const MAX_OFFLINE_PUSH_EX_BYTES: usize = 4096;
pub const MAX_OFFLINE_PUSH_SOUND_BYTES: usize = 128;
pub const MAX_IOS_BADGE_COUNT: i32 = 1_000_000;
pub const UNKNOWN_SENDER_PLATFORM: &str = "unknown";

pub const fn default_client_format_version() -> i32 {
    DEFAULT_CLIENT_FORMAT_VERSION
}

pub const fn legacy_request_fingerprint_version() -> u8 {
    REQUEST_FINGERPRINT_VERSION_V1
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflinePushInfo {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub ex: String,
    #[serde(default)]
    pub ios_push_sound: String,
    #[serde(default)]
    pub ios_badge_count: i32,
}

impl OfflinePushInfo {
    pub fn validate(&self) -> Result<(), MessageMetadataError> {
        if self.title.len() > MAX_OFFLINE_PUSH_TITLE_BYTES
            || self.desc.len() > MAX_OFFLINE_PUSH_DESC_BYTES
            || self.ex.len() > MAX_OFFLINE_PUSH_EX_BYTES
            || self.ios_push_sound.len() > MAX_OFFLINE_PUSH_SOUND_BYTES
            || !(0..=MAX_IOS_BADGE_COUNT).contains(&self.ios_badge_count)
        {
            return Err(MessageMetadataError::InvalidOfflinePushInfo);
        }
        Ok(())
    }
}

fn deserialize_offline_push_info<'de, D>(
    deserializer: D,
) -> Result<Option<OfflinePushInfo>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<OfflinePushInfo>::deserialize(deserializer)?
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom("offline_push_info must be an object"))
}

/// Client metadata accepted by the v5 message.send metadata object (and, for
/// the HTTP acceptance path, by its nested `metadata` field).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageSendMetadata {
    #[serde(default)]
    pub is_online_only: bool,
    #[serde(default)]
    pub not_offline_push: bool,
    #[serde(default)]
    pub at_user_id_list: Vec<SnowflakeId>,
    #[serde(default)]
    pub at_all: bool,
    #[serde(default)]
    pub attached_info: String,
    #[serde(default)]
    pub ex: String,
    #[serde(
        default,
        deserialize_with = "deserialize_offline_push_info",
        skip_serializing_if = "Option::is_none"
    )]
    pub offline_push_info: Option<OfflinePushInfo>,
    #[serde(default = "default_client_format_version")]
    pub client_format_version: i32,
}

impl Default for MessageSendMetadata {
    fn default() -> Self {
        Self {
            is_online_only: false,
            not_offline_push: false,
            at_user_id_list: Vec::new(),
            at_all: false,
            attached_info: String::new(),
            ex: String::new(),
            offline_push_info: None,
            client_format_version: DEFAULT_CLIENT_FORMAT_VERSION,
        }
    }
}

impl MessageSendMetadata {
    pub fn validate(&self) -> Result<(), MessageMetadataError> {
        if self.at_user_id_list.len() > MAX_AT_USER_IDS {
            return Err(MessageMetadataError::TooManyMentions);
        }
        let mut seen = HashSet::with_capacity(self.at_user_id_list.len());
        for id in &self.at_user_id_list {
            if !seen.insert(*id) {
                return Err(MessageMetadataError::DuplicateMention);
            }
        }
        if self.attached_info.len() > MAX_ATTACHED_INFO_BYTES {
            return Err(MessageMetadataError::AttachedInfoTooLong);
        }
        if self.ex.len() > MAX_EX_BYTES {
            return Err(MessageMetadataError::ExTooLong);
        }
        if let Some(info) = &self.offline_push_info {
            info.validate()?;
        }
        if !(1..=i32::MAX).contains(&self.client_format_version) {
            return Err(MessageMetadataError::ClientFormatVersionOutOfRange);
        }
        Ok(())
    }

    pub const fn flags(&self) -> ClientMessageFlags {
        ClientMessageFlags {
            is_online_only: self.is_online_only,
            not_offline_push: self.not_offline_push,
        }
    }

    /// A version-1 persisted message can only be safely matched by a request
    /// whose metadata is indistinguishable from an old client (no metadata).
    pub fn is_legacy_compatible(&self) -> bool {
        !self.is_online_only
            && !self.not_offline_push
            && self.at_user_id_list.is_empty()
            && !self.at_all
            && self.attached_info.is_empty()
            && self.ex.is_empty()
            && self.offline_push_info.is_none()
            && self.client_format_version == DEFAULT_CLIENT_FORMAT_VERSION
    }

    pub fn from_server(metadata: &MessageMetadata, client_flags: ClientMessageFlags) -> Self {
        Self {
            is_online_only: client_flags.is_online_only,
            not_offline_push: client_flags.not_offline_push,
            at_user_id_list: metadata.at_user_id_list.clone(),
            at_all: metadata.at_all,
            attached_info: metadata.attached_info.clone(),
            ex: metadata.ex.clone(),
            offline_push_info: metadata.offline_push_info.clone(),
            client_format_version: metadata.client_format_version,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageMetadataError {
    TooManyMentions,
    DuplicateMention,
    AttachedInfoTooLong,
    ExTooLong,
    InvalidOfflinePushInfo,
    ClientFormatVersionOutOfRange,
    InvalidSenderPlatform,
}

/// Normalizes a server-derived sender platform. Identity device platforms are
/// user-controlled input, so malformed values fall back to `unknown` instead
/// of failing an otherwise valid message send.
pub fn normalize_sender_platform(raw: &str) -> String {
    if raw.is_empty() || raw.chars().count() > 32 || raw.len() > 128 {
        UNKNOWN_SENDER_PLATFORM.to_owned()
    } else {
        raw.to_owned()
    }
}

/// Effective server-side metadata carried in internal events and persisted on
/// the message row. Field names and semantics follow the v5 server metadata
/// contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageMetadata {
    pub sender_platform: String,
    pub options: MessageOptions,
    pub at_user_id_list: Vec<SnowflakeId>,
    pub at_all: bool,
    pub attached_info: String,
    pub ex: String,
    pub offline_push_info: Option<OfflinePushInfo>,
    pub client_format_version: i32,
}

impl Default for MessageMetadata {
    fn default() -> Self {
        Self {
            sender_platform: UNKNOWN_SENDER_PLATFORM.to_owned(),
            options: MessageOptions::user_message_defaults(),
            at_user_id_list: Vec::new(),
            at_all: false,
            attached_info: String::new(),
            ex: String::new(),
            offline_push_info: None,
            client_format_version: DEFAULT_CLIENT_FORMAT_VERSION,
        }
    }
}

impl MessageMetadata {
    pub fn from_send(
        send: &MessageSendMetadata,
        options: MessageOptions,
        sender_platform: &str,
    ) -> Self {
        Self {
            sender_platform: normalize_sender_platform(sender_platform),
            options,
            at_user_id_list: send.at_user_id_list.clone(),
            at_all: send.at_all,
            attached_info: send.attached_info.clone(),
            ex: send.ex.clone(),
            offline_push_info: send.offline_push_info.clone(),
            client_format_version: send.client_format_version,
        }
    }

    pub fn validate(&self) -> Result<(), MessageMetadataError> {
        let platform_chars = self.sender_platform.chars().count();
        if platform_chars == 0 || platform_chars > 32 || self.sender_platform.len() > 128 {
            return Err(MessageMetadataError::InvalidSenderPlatform);
        }
        if self.at_user_id_list.len() > MAX_AT_USER_IDS {
            return Err(MessageMetadataError::TooManyMentions);
        }
        let mut seen = HashSet::with_capacity(self.at_user_id_list.len());
        for id in &self.at_user_id_list {
            if !seen.insert(*id) {
                return Err(MessageMetadataError::DuplicateMention);
            }
        }
        if self.attached_info.len() > MAX_ATTACHED_INFO_BYTES {
            return Err(MessageMetadataError::AttachedInfoTooLong);
        }
        if self.ex.len() > MAX_EX_BYTES {
            return Err(MessageMetadataError::ExTooLong);
        }
        if let Some(info) = &self.offline_push_info {
            info.validate()?;
        }
        if !(1..=i32::MAX).contains(&self.client_format_version) {
            return Err(MessageMetadataError::ClientFormatVersionOutOfRange);
        }
        Ok(())
    }
}

fn update_bytes(digest: &mut Sha256, bytes: &[u8]) {
    digest.update((bytes.len() as u64).to_be_bytes());
    digest.update(bytes);
}

/// Historical v1 fingerprint: `SHA-256(content_type NUL content)`.
pub fn request_hash_v1(content_type: &str, content: &str) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(content_type.as_bytes());
    digest.update([0u8]);
    digest.update(content.as_bytes());
    digest.finalize().into()
}

/// Version 2 fingerprint over content and every client metadata field that
/// can affect semantics. The canonical binary layout is frozen in the current
/// contract; changing it requires a new version.
pub fn request_hash_v2(
    content_type: &str,
    content: &str,
    metadata: &MessageSendMetadata,
) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"syncwave.message.request.v2\0");
    update_bytes(&mut digest, content_type.as_bytes());
    update_bytes(&mut digest, content.as_bytes());
    digest.update([(metadata.is_online_only as u8) | ((metadata.not_offline_push as u8) << 1)]);
    digest.update((metadata.at_user_id_list.len() as u64).to_be_bytes());
    for id in &metadata.at_user_id_list {
        digest.update(id.get().to_be_bytes());
    }
    digest.update([metadata.at_all as u8]);
    update_bytes(&mut digest, metadata.attached_info.as_bytes());
    update_bytes(&mut digest, metadata.ex.as_bytes());
    match &metadata.offline_push_info {
        None => digest.update([0u8]),
        Some(info) => {
            digest.update([1u8]);
            update_bytes(&mut digest, info.title.as_bytes());
            update_bytes(&mut digest, info.desc.as_bytes());
            update_bytes(&mut digest, info.ex.as_bytes());
            update_bytes(&mut digest, info.ios_push_sound.as_bytes());
            digest.update(info.ios_badge_count.to_be_bytes());
        }
    }
    digest.update(metadata.client_format_version.to_be_bytes());
    digest.finalize().into()
}

/// Recomputes v2 from the effective server metadata plus the raw client flags
/// carried by an internal event.
pub fn request_hash_v2_from_server(
    content_type: &str,
    content: &str,
    metadata: &MessageMetadata,
    client_flags: ClientMessageFlags,
) -> [u8; 32] {
    let send = MessageSendMetadata::from_server(metadata, client_flags);
    request_hash_v2(content_type, content, &send)
}

pub const fn valid_request_fingerprint_version(version: u8) -> bool {
    matches!(
        version,
        REQUEST_FINGERPRINT_VERSION_V1 | REQUEST_FINGERPRINT_VERSION_V2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_send_metadata() -> MessageSendMetadata {
        MessageSendMetadata {
            is_online_only: false,
            not_offline_push: true,
            at_user_id_list: vec![
                SnowflakeId::from_raw(123).expect("id"),
                SnowflakeId::from_raw(456).expect("id"),
            ],
            at_all: true,
            attached_info: "attached".into(),
            ex: "ext".into(),
            offline_push_info: Some(OfflinePushInfo {
                title: "t".into(),
                desc: "d".into(),
                ex: "e".into(),
                ios_push_sound: "sound".into(),
                ios_badge_count: 3,
            }),
            client_format_version: 1,
        }
    }

    #[test]
    fn legacy_v1_hash_matches_published_formula() {
        assert_eq!(
            hex::encode(request_hash_v1("text/plain", "hello")),
            "97ef98f924d843749ab0e7f56c8362af9c86e7d214492543f8dbfb6cdf679037"
        );
    }

    #[test]
    fn v2_fingerprints_match_independent_vectors() {
        assert_eq!(
            hex::encode(request_hash_v2(
                "text/plain",
                "hello",
                &sample_send_metadata()
            )),
            "6abe7fafbe3ae2179771ec5a077e68f66fb6722e67bca3446ab612fb0ca91108"
        );
        assert_eq!(
            hex::encode(request_hash_v2(
                "text/plain",
                "hello",
                &MessageSendMetadata::default()
            )),
            "fe8ab46dc1546233873c0e706f690ab6cd34eb34cd17b0d7325131b1bbadd474"
        );
    }

    #[test]
    fn every_semantic_metadata_field_changes_the_v2_fingerprint() {
        let baseline = request_hash_v2("text/plain", "hello", &sample_send_metadata());
        let mutations: Vec<MessageSendMetadata> = [
            MessageSendMetadata {
                is_online_only: true,
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                not_offline_push: false,
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                at_user_id_list: vec![SnowflakeId::from_raw(123).expect("id")],
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                at_all: false,
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                attached_info: "other".into(),
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                ex: "other".into(),
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                offline_push_info: None,
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                offline_push_info: Some(OfflinePushInfo {
                    ios_badge_count: 4,
                    ..sample_send_metadata()
                        .offline_push_info
                        .expect("offline info")
                }),
                ..sample_send_metadata()
            },
            MessageSendMetadata {
                client_format_version: 2,
                ..sample_send_metadata()
            },
        ]
        .into_iter()
        .collect();
        for (index, changed) in mutations.into_iter().enumerate() {
            assert_ne!(
                baseline,
                request_hash_v2("text/plain", "hello", &changed),
                "mutation {index} did not change the fingerprint"
            );
        }
        assert_ne!(
            baseline,
            request_hash_v2("custom", "hello", &sample_send_metadata())
        );
        assert_ne!(
            baseline,
            request_hash_v2("text/plain", "hello!", &sample_send_metadata())
        );
    }

    #[test]
    fn client_metadata_limits_are_enforced() {
        assert!(MessageSendMetadata::default().validate().is_ok());
        assert_eq!(
            MessageSendMetadata {
                at_user_id_list: vec![SnowflakeId::from_raw(1).expect("id"); 2],
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::DuplicateMention)
        );
        assert_eq!(
            MessageSendMetadata {
                at_user_id_list: (1..=1001)
                    .map(|value| SnowflakeId::from_raw(value).expect("id"))
                    .collect(),
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::TooManyMentions)
        );
        assert_eq!(
            MessageSendMetadata {
                attached_info: "x".repeat(MAX_ATTACHED_INFO_BYTES + 1),
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::AttachedInfoTooLong)
        );
        assert_eq!(
            MessageSendMetadata {
                ex: "x".repeat(MAX_EX_BYTES + 1),
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::ExTooLong)
        );
        assert_eq!(
            MessageSendMetadata {
                offline_push_info: Some(OfflinePushInfo {
                    title: "x".repeat(MAX_OFFLINE_PUSH_TITLE_BYTES + 1),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::InvalidOfflinePushInfo)
        );
        assert_eq!(
            MessageSendMetadata {
                offline_push_info: Some(OfflinePushInfo {
                    ios_badge_count: -1,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::InvalidOfflinePushInfo)
        );
        assert_eq!(
            MessageSendMetadata {
                client_format_version: 0,
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::ClientFormatVersionOutOfRange)
        );
    }

    #[test]
    fn legacy_compatibility_requires_all_metadata_defaults() {
        assert!(MessageSendMetadata::default().is_legacy_compatible());
        for changed in [
            MessageSendMetadata {
                is_online_only: true,
                ..Default::default()
            },
            MessageSendMetadata {
                not_offline_push: true,
                ..Default::default()
            },
            MessageSendMetadata {
                at_user_id_list: vec![SnowflakeId::from_raw(1).expect("id")],
                ..Default::default()
            },
            MessageSendMetadata {
                at_all: true,
                ..Default::default()
            },
            MessageSendMetadata {
                attached_info: "x".into(),
                ..Default::default()
            },
            MessageSendMetadata {
                ex: "x".into(),
                ..Default::default()
            },
            MessageSendMetadata {
                offline_push_info: Some(OfflinePushInfo::default()),
                ..Default::default()
            },
            MessageSendMetadata {
                client_format_version: 2,
                ..Default::default()
            },
        ] {
            assert!(!changed.is_legacy_compatible());
        }
    }

    #[test]
    fn server_metadata_reconstructs_the_same_v2_fingerprint() {
        let send = sample_send_metadata();
        let metadata =
            MessageMetadata::from_send(&send, MessageOptions::notification_defaults(), "win32");
        assert_eq!(metadata.sender_platform, "win32");
        assert_eq!(
            request_hash_v2_from_server("text/plain", "hello", &metadata, send.flags()),
            request_hash_v2("text/plain", "hello", &send)
        );
    }

    #[test]
    fn client_metadata_rejects_server_fields_and_null_offline_push_info() {
        assert!(serde_json::from_str::<MessageSendMetadata>(
            r#"{"is_online_only":false,"options":{}}"#
        )
        .is_err());
        assert!(
            serde_json::from_str::<MessageSendMetadata>(r#"{"offline_push_info":null}"#).is_err()
        );
        let omitted = serde_json::from_str::<MessageSendMetadata>("{}").expect("defaults");
        assert_eq!(omitted, MessageSendMetadata::default());
        assert_eq!(omitted.client_format_version, 1);
        let empty_object =
            serde_json::from_str::<MessageSendMetadata>(r#"{"offline_push_info":{}}"#)
                .expect("empty push info object");
        assert_eq!(
            empty_object.offline_push_info,
            Some(OfflinePushInfo::default())
        );
        assert_eq!(send_flags_compat(), ClientMessageFlags::default());
    }

    fn send_flags_compat() -> ClientMessageFlags {
        MessageSendMetadata::default().flags()
    }

    #[test]
    fn server_metadata_defaults_and_validation_match_v5_limits() {
        let metadata = MessageMetadata::default();
        assert_eq!(metadata.sender_platform, UNKNOWN_SENDER_PLATFORM);
        assert_eq!(metadata.options, MessageOptions::user_message_defaults());
        assert_eq!(metadata.client_format_version, 1);
        assert!(metadata.validate().is_ok());
        assert_eq!(
            MessageMetadata {
                sender_platform: "x".repeat(33),
                ..Default::default()
            }
            .validate(),
            Err(MessageMetadataError::InvalidSenderPlatform)
        );
        assert_eq!(normalize_sender_platform(""), UNKNOWN_SENDER_PLATFORM);
        assert_eq!(normalize_sender_platform("win32"), "win32");
    }

    #[test]
    fn only_v1_and_v2_fingerprint_versions_are_accepted() {
        assert!(valid_request_fingerprint_version(
            REQUEST_FINGERPRINT_VERSION_V1
        ));
        assert!(valid_request_fingerprint_version(
            REQUEST_FINGERPRINT_VERSION_V2
        ));
        assert!(!valid_request_fingerprint_version(0));
        assert!(!valid_request_fingerprint_version(3));
    }
}
