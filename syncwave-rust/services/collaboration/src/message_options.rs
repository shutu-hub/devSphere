//! Effective message and notification options used to route outbound events.
//!
//! An empty options map on a normal user message enables history, persistence,
//! and delivery. Clients opt into special handling through explicit flags.

use serde::{Deserialize, Serialize};

/// The exact 11 keys required by the v5 server event metadata `options` object.
pub const MESSAGE_OPTION_KEYS: [&str; 11] = [
    "is_not_notification",
    "is_send_msg",
    "is_history",
    "is_persistent",
    "is_offline_push",
    "is_unread_count",
    "is_conversation_update",
    "is_sender_sync",
    "is_not_private",
    "is_sender_conversation_update",
    "is_reaction_from_cache",
];

/// Explicit server-computed options. Clients can only read these through
/// `message.created`/`message.ephemeral`/`stream.completed` metadata.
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
    /// Effective values for a normal user message with an empty options map.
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

    /// Notification defaults enable sender sync. All other options start disabled.
    pub const fn notification_defaults() -> Self {
        Self {
            is_not_notification: false,
            is_send_msg: false,
            is_history: false,
            is_persistent: false,
            is_offline_push: false,
            is_unread_count: false,
            is_conversation_update: false,
            is_sender_sync: true,
            is_not_private: false,
            is_sender_conversation_update: false,
            is_reaction_from_cache: false,
        }
    }

    /// Recompute options for a user-originated client message.
    ///
    /// The two client flags are `is_online_only` and `not_offline_push`; all
    /// other options are server-managed. `private_chat` is server-derived from
    /// the conversation setting (never supplied by the client).
    ///
    /// A stream message must keep its persistent identity; combining it with
    /// `is_online_only=true` is rejected instead of silently creating an
    /// ephemeral/non-history stream. Typing and `custom_online_only` are always
    /// ephemeral. `custom_not_trigger_conversation` and reaction updates keep
    /// their persistent history identity even if `is_online_only` is present,
    /// while forcing their contract-defined notification/conversation fields
    /// off.
    pub fn for_user_message(
        kind: UserMessageKind,
        flags: ClientMessageFlags,
        private_chat: bool,
    ) -> Result<Self, MessageOptionRejection> {
        if kind == UserMessageKind::Stream && flags.is_online_only {
            return Err(MessageOptionRejection::StreamRequiresPersistence);
        }
        let mut options = Self::user_message_defaults();
        let forced_ephemeral = matches!(
            kind,
            UserMessageKind::Typing | UserMessageKind::CustomOnlineOnly
        );
        if forced_ephemeral || (flags.is_online_only && kind == UserMessageKind::Normal) {
            options.make_ephemeral();
        }
        if matches!(
            kind,
            UserMessageKind::CustomNotTriggerConversation
                | UserMessageKind::ReactionModifier
                | UserMessageKind::ReactionDeleter
        ) {
            options.is_unread_count = false;
            options.is_offline_push = false;
            options.is_conversation_update = false;
            options.is_sender_conversation_update = false;
        }
        if flags.not_offline_push {
            options.is_offline_push = false;
        }
        if private_chat {
            options.is_not_private = false;
        }
        Ok(options)
    }

    /// Recompute options for a server-originated notification.
    ///
    /// The policy is server configuration, not a client-settable field.
    pub fn for_notification(policy: NotificationPolicy) -> Self {
        let mut options = Self::notification_defaults();
        if policy.send_message {
            options.is_send_msg = true;
            options.is_unread_count = true;
        }
        options.is_offline_push = policy.offline_push;
        if policy.reliability == NotificationReliability::ReliableNoMessage {
            options.is_history = true;
            options.is_persistent = true;
        }
        options
    }

    /// Routes messages and notifications to history or online-only delivery.
    pub const fn bucket(&self) -> MessageBucket {
        match (self.is_not_notification, self.is_history) {
            (true, true) => MessageBucket::HistoryMessage,
            (true, false) => MessageBucket::OnlineOnlyMessage,
            (false, true) => MessageBucket::HistoryNotification,
            (false, false) => MessageBucket::OnlineOnlyNotification,
        }
    }

    /// The stage destination for this frozen four-bucket classification.
    ///
    /// History messages (including history notifications) keep a room
    /// sequence, cache and PostgreSQL persistence. Online-only messages
    /// (including online-only notifications) are delivered as ephemeral
    /// online events without touching those durable facts.
    pub const fn disposition(&self) -> MessageDisposition {
        match self.bucket() {
            MessageBucket::HistoryMessage | MessageBucket::HistoryNotification => {
                MessageDisposition::Persistent
            }
            MessageBucket::OnlineOnlyMessage | MessageBucket::OnlineOnlyNotification => {
                MessageDisposition::Ephemeral
            }
        }
    }

    /// Consumers must reject options that disagree on history and persistence.
    pub const fn history_and_persistence_agree(&self) -> bool {
        self.is_history == self.is_persistent
    }

    fn make_ephemeral(&mut self) {
        self.is_history = false;
        self.is_persistent = false;
        self.is_offline_push = false;
        self.is_unread_count = false;
        self.is_conversation_update = false;
        self.is_sender_sync = false;
        self.is_sender_conversation_update = false;
    }
}

/// Client metadata flags accepted by the v5 `message.send` path.
///
/// The 11 options above are never accepted as client input; an unknown field
/// such as `options` must be rejected by the protocol/acceptance layer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientMessageFlags {
    #[serde(default)]
    pub is_online_only: bool,
    #[serde(default)]
    pub not_offline_push: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserMessageKind {
    Normal,
    Typing,
    Stream,
    CustomNotTriggerConversation,
    CustomOnlineOnly,
    ReactionModifier,
    ReactionDeleter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationReliability {
    Unreliable,
    ReliableNoMessage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationPolicy {
    pub send_message: bool,
    pub reliability: NotificationReliability,
    pub offline_push: bool,
}

/// The queue category selected by the effective message options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageBucket {
    HistoryMessage,
    OnlineOnlyMessage,
    HistoryNotification,
    OnlineOnlyNotification,
}

/// The two durable-vs-online pipeline destinations implied by Options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageDisposition {
    Persistent,
    Ephemeral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageOptionRejection {
    StreamRequiresPersistence,
}

impl MessageOptionRejection {
    pub const fn code(self) -> &'static str {
        "invalid_option"
    }

    pub const fn reason(self) -> &'static str {
        "stream_requires_persistence"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::Value;
    use std::collections::HashSet;

    const MATRIX_JSON: &str = include_str!("../../../tests/fixture/message_options_matrix.json");

    #[derive(Debug, Deserialize)]
    struct MatrixFixture {
        contract_version: u32,
        protocol: String,
        client_flag_fields: Vec<String>,
        options_keys: Vec<String>,
        client_cases: Vec<ClientCase>,
        notification_cases: Vec<NotificationCase>,
    }

    #[derive(Debug, Deserialize)]
    struct ClientCase {
        id: String,
        kind: UserMessageKind,
        client_flags: ClientMessageFlags,
        private_chat: bool,
        expected_options: Option<MessageOptions>,
        expected_bucket: Option<MessageBucket>,
        expected_error: Option<ExpectedError>,
    }

    #[derive(Debug, Deserialize)]
    struct NotificationCase {
        id: String,
        policy: NotificationPolicy,
        expected_options: MessageOptions,
        expected_bucket: MessageBucket,
    }

    #[derive(Debug, Deserialize)]
    struct ExpectedError {
        code: String,
        reason: String,
    }

    fn fixture() -> MatrixFixture {
        serde_json::from_str(MATRIX_JSON).expect("valid options matrix fixture")
    }

    #[test]
    fn options_serialize_to_the_exact_v5_key_set() {
        let value = serde_json::to_value(MessageOptions::notification_defaults())
            .expect("serialize message options");
        let object = value.as_object().expect("object");
        assert_eq!(object.len(), MESSAGE_OPTION_KEYS.len());
        for key in MESSAGE_OPTION_KEYS {
            assert!(
                matches!(object.get(key), Some(Value::Bool(_))),
                "missing {key}"
            );
        }
        assert!(
            serde_json::from_str::<MessageOptions>(
                r#"{"is_not_notification":true,"is_send_msg":true,"is_history":true,"is_persistent":true,"is_offline_push":true,"is_unread_count":true,"is_conversation_update":true,"is_sender_sync":true,"is_not_private":true,"is_sender_conversation_update":true,"is_reaction_from_cache":true}"#
            )
            .is_ok()
        );
        assert!(
            serde_json::from_str::<MessageOptions>(
                r#"{"is_not_notification":true,"is_send_msg":true,"is_history":true,"is_persistent":true,"is_offline_push":true,"is_unread_count":true,"is_conversation_update":true,"is_sender_sync":true,"is_not_private":true,"is_sender_conversation_update":true,"is_reaction_from_cache":true,"options":{}}"#
            )
            .is_err()
        );
        assert!(serde_json::from_str::<MessageOptions>("{}").is_err());
    }

    #[test]
    fn client_flags_cannot_smuggle_server_options() {
        assert_eq!(
            serde_json::from_str::<ClientMessageFlags>("{}").unwrap(),
            ClientMessageFlags::default()
        );
        assert!(serde_json::from_str::<ClientMessageFlags>(
            r#"{"is_online_only":true,"options":{"is_history":false}}"#
        )
        .is_err());
    }

    #[test]
    fn user_defaults_apply_when_the_options_map_is_empty() {
        let options = MessageOptions::user_message_defaults();
        assert!(options.is_history);
        assert!(options.is_persistent);
        assert!(options.is_offline_push);
        assert!(options.is_unread_count);
        assert!(options.is_conversation_update);
        assert!(options.is_sender_sync);
        assert!(options.is_sender_conversation_update);
        assert!(options.is_reaction_from_cache);
        assert_eq!(options.bucket(), MessageBucket::HistoryMessage);
    }

    #[test]
    fn user_client_matrix_matches_the_frozen_classifier() {
        let fixture = fixture();
        assert_eq!(fixture.contract_version, 1);
        assert_eq!(fixture.protocol, "syncwave.ws.v5");
        assert_eq!(
            fixture.client_flag_fields,
            vec!["is_online_only".to_string(), "not_offline_push".to_string()]
        );
        assert_eq!(
            fixture
                .options_keys
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice(),
            MESSAGE_OPTION_KEYS.as_slice()
        );

        let mut ids = HashSet::new();
        let mut combinations = HashSet::new();
        for case in &fixture.client_cases {
            assert!(
                ids.insert(case.id.as_str()),
                "duplicate case id {}",
                case.id
            );
            combinations.insert((
                case.kind,
                case.client_flags.is_online_only,
                case.client_flags.not_offline_push,
                case.private_chat,
            ));
            let result =
                MessageOptions::for_user_message(case.kind, case.client_flags, case.private_chat);
            if let Some(expected_error) = &case.expected_error {
                let error = result.expect_err(&case.id);
                assert_eq!(error.code(), expected_error.code.as_str(), "{}", case.id);
                assert_eq!(
                    error.reason(),
                    expected_error.reason.as_str(),
                    "{}",
                    case.id
                );
                assert!(case.expected_options.is_none());
                assert!(case.expected_bucket.is_none());
            } else {
                let options = result.expect(&case.id);
                assert_eq!(
                    options,
                    case.expected_options.expect("expected options"),
                    "{}",
                    case.id
                );
                assert_eq!(
                    options.bucket(),
                    case.expected_bucket.expect("expected bucket"),
                    "{}",
                    case.id
                );
            }
        }
        assert_eq!(ids.len(), 56);
        assert_eq!(combinations.len(), 56);
        assert_eq!(
            fixture
                .client_cases
                .iter()
                .filter(|case| case.expected_error.is_some())
                .count(),
            4
        );
    }

    #[test]
    fn notification_matrix_matches_the_frozen_classifier() {
        let fixture = fixture();
        let mut ids = HashSet::new();
        let mut policies = HashSet::new();
        for case in &fixture.notification_cases {
            assert!(
                ids.insert(case.id.as_str()),
                "duplicate case id {}",
                case.id
            );
            policies.insert((
                case.policy.send_message,
                case.policy.reliability,
                case.policy.offline_push,
            ));
            let options = MessageOptions::for_notification(case.policy);
            assert_eq!(options, case.expected_options, "{}", case.id);
            assert_eq!(options.bucket(), case.expected_bucket, "{}", case.id);
            assert!(!options.is_not_notification);
            assert!(!options.is_not_private);
            assert!(options.is_sender_sync);
            assert!(!options.is_conversation_update);
            assert!(!options.is_sender_conversation_update);
            assert!(!options.is_reaction_from_cache);
        }
        assert_eq!(ids.len(), 8);
        assert_eq!(policies.len(), 8);
    }

    #[test]
    fn typing_is_always_ephemeral_even_without_the_online_only_flag() {
        let options = MessageOptions::for_user_message(
            UserMessageKind::Typing,
            ClientMessageFlags::default(),
            false,
        )
        .expect("typing is a valid user message kind");
        assert!(!options.is_history);
        assert!(!options.is_persistent);
        assert!(!options.is_offline_push);
        assert!(!options.is_unread_count);
        assert!(!options.is_conversation_update);
        assert!(!options.is_sender_sync);
        assert!(!options.is_sender_conversation_update);
        assert_eq!(options.bucket(), MessageBucket::OnlineOnlyMessage);
    }

    #[test]
    fn disposition_maps_all_four_buckets_to_their_pipeline_paths() {
        let history_message = MessageOptions::user_message_defaults();
        assert_eq!(history_message.bucket(), MessageBucket::HistoryMessage);
        assert_eq!(
            history_message.disposition(),
            MessageDisposition::Persistent
        );
        assert!(history_message.history_and_persistence_agree());
        let mut mismatched = history_message;
        mismatched.is_history = false;
        assert!(!mismatched.history_and_persistence_agree());
        mismatched.is_persistent = false;
        assert!(mismatched.history_and_persistence_agree());

        let online_message = MessageOptions::for_user_message(
            UserMessageKind::Normal,
            ClientMessageFlags {
                is_online_only: true,
                not_offline_push: false,
            },
            false,
        )
        .expect("online-only user message");
        assert_eq!(online_message.bucket(), MessageBucket::OnlineOnlyMessage);
        assert_eq!(online_message.disposition(), MessageDisposition::Ephemeral);
        assert!(online_message.history_and_persistence_agree());

        let history_notification = MessageOptions::for_notification(NotificationPolicy {
            send_message: false,
            reliability: NotificationReliability::ReliableNoMessage,
            offline_push: false,
        });
        assert_eq!(
            history_notification.bucket(),
            MessageBucket::HistoryNotification
        );
        assert_eq!(
            history_notification.disposition(),
            MessageDisposition::Persistent
        );
        assert!(history_notification.history_and_persistence_agree());

        let online_notification = MessageOptions::for_notification(NotificationPolicy {
            send_message: false,
            reliability: NotificationReliability::Unreliable,
            offline_push: false,
        });
        assert_eq!(
            online_notification.bucket(),
            MessageBucket::OnlineOnlyNotification
        );
        assert_eq!(
            online_notification.disposition(),
            MessageDisposition::Ephemeral
        );
        assert!(online_notification.history_and_persistence_agree());
    }

    #[test]
    fn stream_cannot_be_declared_online_only() {
        let rejection = MessageOptions::for_user_message(
            UserMessageKind::Stream,
            ClientMessageFlags {
                is_online_only: true,
                not_offline_push: false,
            },
            false,
        )
        .expect_err("stream requires persistent history");
        assert_eq!(rejection.code(), "invalid_option");
        assert_eq!(rejection.reason(), "stream_requires_persistence");
    }

    #[test]
    fn new_content_classes_apply_the_frozen_contract_overrides() {
        let flags = ClientMessageFlags {
            is_online_only: true,
            not_offline_push: true,
        };
        for kind in [
            UserMessageKind::CustomNotTriggerConversation,
            UserMessageKind::ReactionModifier,
            UserMessageKind::ReactionDeleter,
        ] {
            let options = MessageOptions::for_user_message(kind, flags, false)
                .expect("special persistent content");
            assert!(options.is_history);
            assert!(options.is_persistent);
            assert!(options.is_sender_sync);
            assert!(!options.is_unread_count);
            assert!(!options.is_offline_push);
            assert!(!options.is_conversation_update);
            assert!(!options.is_sender_conversation_update);
            assert_eq!(options.bucket(), MessageBucket::HistoryMessage);
        }
        for kind in [UserMessageKind::Typing, UserMessageKind::CustomOnlineOnly] {
            let options =
                MessageOptions::for_user_message(kind, ClientMessageFlags::default(), false)
                    .expect("always-ephemeral content");
            assert!(!options.is_history);
            assert!(!options.is_persistent);
            assert!(!options.is_offline_push);
            assert!(!options.is_unread_count);
            assert!(!options.is_conversation_update);
            assert!(!options.is_sender_sync);
            assert!(!options.is_sender_conversation_update);
            assert_eq!(options.bucket(), MessageBucket::OnlineOnlyMessage);
        }
        let special_private = MessageOptions::for_user_message(
            UserMessageKind::ReactionModifier,
            ClientMessageFlags::default(),
            true,
        )
        .expect("private reaction");
        assert!(!special_private.is_not_private);
        assert!(special_private.is_history);
    }
}
