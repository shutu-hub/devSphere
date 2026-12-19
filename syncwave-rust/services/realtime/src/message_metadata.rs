//! Realtime copies of the v5 server message metadata shape.
//!
//! Realtime is a separate service and must not depend on Collaboration's
//! crate. These types therefore mirror the frozen wire contract in
//! `docs/engineering/openim-ws-v5-protocol-contract.md` and validate the same
//! bounded fields before Push builds a frame or a Gateway forwards one.
//! Collaboration remains the writer of message metadata; this copy is only a
//! transport check.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use syncwave_platform::id::SnowflakeId;

pub(crate) const DEFAULT_CLIENT_FORMAT_VERSION: i32 = 1;
pub(crate) const MAX_AT_USER_IDS: usize = 1_000;
pub(crate) const MAX_ATTACHED_INFO_BYTES: usize = 4_096;
pub(crate) const MAX_EX_BYTES: usize = 4_096;
pub(crate) const MAX_OFFLINE_PUSH_TITLE_BYTES: usize = 256;
pub(crate) const MAX_OFFLINE_PUSH_DESC_BYTES: usize = 2_048;
pub(crate) const MAX_OFFLINE_PUSH_EX_BYTES: usize = 4_096;
pub(crate) const MAX_OFFLINE_PUSH_SOUND_BYTES: usize = 128;
pub(crate) const MAX_IOS_BADGE_COUNT: i32 = 1_000_000;
pub(crate) const UNKNOWN_SENDER_PLATFORM: &str = "unknown";

/// The exact 11 server-computed options carried by v5 frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageOptions {
    pub is_not_notification: bool,
    pub is_send_msg: bool,
    pub is_history: bool,
    pub is_persistent: bool,
    pub is_offline_push: bool,
    pub is_unread_count: bool,
    pub is_conversation_update: bool,
    pub is_sender_sync: bool,
    pub is_not_private: bool,
    pub is_sender_conversation_update: bool,
    pub is_reaction_from_cache: bool,
}

impl MessageOptions {
    /// Default effective values for a normal history message. This is used
    /// only to upgrade a legacy internal `message.created` event that predates
    /// metadata; it is valid because an old event is always a history message.
    pub const fn user_message_defaults() -> Self {
        Self {
            is_not_notification: true,
            is_send_msg: true,
            is_history: true,
            is_persistent: true,
            is_offline_push: true,
            is_unread_count: true,
            is_conversation_update: true,
            is_sender_sync: true,
            is_not_private: true,
            is_sender_conversation_update: true,
            is_reaction_from_cache: true,
        }
    }

    /// Metadata and event type must agree: the frozen Options matrix keeps
    /// history and persistence equal.
    pub const fn history_and_persistence_agree(&self) -> bool {
        self.is_history == self.is_persistent
    }
}

impl Default for MessageOptions {
    fn default() -> Self {
        Self::user_message_defaults()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflinePushInfo {
    pub title: String,
    pub desc: String,
    pub ex: String,
    pub ios_push_sound: String,
    pub ios_badge_count: i32,
}

impl OfflinePushInfo {
    fn is_valid(&self) -> bool {
        self.title.len() <= MAX_OFFLINE_PUSH_TITLE_BYTES
            && self.desc.len() <= MAX_OFFLINE_PUSH_DESC_BYTES
            && self.ex.len() <= MAX_OFFLINE_PUSH_EX_BYTES
            && self.ios_push_sound.len() <= MAX_OFFLINE_PUSH_SOUND_BYTES
            && (0..=MAX_IOS_BADGE_COUNT).contains(&self.ios_badge_count)
    }
}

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
    /// Validates the bounded server metadata fields carried on v5 frames.
    pub fn is_valid(&self) -> bool {
        let platform_chars = self.sender_platform.chars().count();
        if platform_chars == 0
            || platform_chars > 32
            || self.sender_platform.len() > 128
            || !self.options.history_and_persistence_agree()
        {
            return false;
        }
        if self.at_user_id_list.len() > MAX_AT_USER_IDS {
            return false;
        }
        let mut seen = HashSet::with_capacity(self.at_user_id_list.len());
        for id in &self.at_user_id_list {
            if !seen.insert(*id) {
                return false;
            }
        }
        if self.attached_info.len() > MAX_ATTACHED_INFO_BYTES
            || self.ex.len() > MAX_EX_BYTES
            || !(1..=i32::MAX).contains(&self.client_format_version)
        {
            return false;
        }
        self.offline_push_info
            .as_ref()
            .is_none_or(OfflinePushInfo::is_valid)
    }
}

/// Client metadata accepted by the v5 `message.send` path.
///
/// This mirrors the wire shape validated by Collaboration. Realtime only
/// validates the transport shape here; Collaboration remains the authority for
/// the semantic bounds and server-side option reclassification.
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
        deserialize_with = "deserialize_send_offline_push_info",
        skip_serializing_if = "Option::is_none"
    )]
    pub offline_push_info: Option<SendOfflinePushInfo>,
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendOfflinePushInfo {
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

fn default_client_format_version() -> i32 {
    DEFAULT_CLIENT_FORMAT_VERSION
}

fn deserialize_send_offline_push_info<'de, D>(
    deserializer: D,
) -> Result<Option<SendOfflinePushInfo>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<SendOfflinePushInfo>::deserialize(deserializer)?
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom("offline_push_info must be an object"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    #[test]
    fn defaults_match_a_normal_history_message() {
        let metadata = MessageMetadata::default();
        assert!(metadata.is_valid());
        assert_eq!(metadata.sender_platform, "unknown");
        assert_eq!(metadata.options, MessageOptions::user_message_defaults());
        assert!(metadata.options.is_history);
        assert!(metadata.options.is_persistent);
        assert!(metadata.options.is_sender_sync);
        assert_eq!(metadata.client_format_version, 1);
    }

    #[test]
    fn client_send_metadata_defaults_to_the_current_format_version() {
        let metadata = MessageSendMetadata::default();
        assert_eq!(metadata.client_format_version, 1);
        assert!(metadata.at_user_id_list.is_empty());
        let parsed: MessageSendMetadata =
            serde_json::from_str("{}").expect("empty client metadata");
        assert_eq!(parsed, metadata);
    }

    #[test]
    fn validation_matches_the_frozen_v5_field_limits() {
        let mut metadata = MessageMetadata {
            sender_platform: "x".repeat(33),
            ..Default::default()
        };
        assert!(!metadata.is_valid());
        metadata.sender_platform = "win32".into();
        metadata.at_user_id_list = vec![id(1), id(1)];
        assert!(!metadata.is_valid());
        metadata.at_user_id_list = vec![id(1), id(2)];
        assert!(metadata.is_valid());
        metadata.attached_info = "x".repeat(MAX_ATTACHED_INFO_BYTES + 1);
        assert!(!metadata.is_valid());
        metadata.attached_info.clear();
        metadata.ex = "x".repeat(MAX_EX_BYTES + 1);
        assert!(!metadata.is_valid());
        metadata.ex.clear();
        metadata.offline_push_info = Some(OfflinePushInfo {
            title: "t".into(),
            desc: String::new(),
            ex: String::new(),
            ios_push_sound: String::new(),
            ios_badge_count: MAX_IOS_BADGE_COUNT + 1,
        });
        assert!(!metadata.is_valid());
        metadata.offline_push_info = None;
        metadata.client_format_version = 0;
        assert!(!metadata.is_valid());
        metadata.client_format_version = 1;
        metadata.options.is_history = false;
        assert!(!metadata.is_valid(), "history and persistence must agree");
    }
}
