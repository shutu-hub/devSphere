//! Offline push intent planning and envelope construction for `realtime-push`.
//!
//! Push has no access to device/push-token state. It publishes the
//! provider-supported platform candidates that have no foreground online
//! connection for each target; Notifications resolves active tokens and
//! rechecks session/member/receive facts before creating provider tasks.

use crate::{
    lease::ConnectionLease,
    message_metadata::{MessageMetadata, OfflinePushInfo},
    presence::normalize_platform,
    shard::{notification_intent_msg_id, notification_intent_subject},
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use syncwave_platform::id::{IdGenerator, SnowflakeId};

/// Union of the platforms supported by the notification provider matrix
/// (FCM: ios/android/web, JPush: ios/android, GeTui: android), sorted by
/// UTF-8 code point order.
pub(crate) const SUPPORTED_OFFLINE_PLATFORMS: [&str; 3] = ["android", "ios", "web"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfflineTarget {
    pub user_id: SnowflakeId,
    pub target_platforms: Vec<String>,
}

pub(crate) struct OfflineIntentContext<'a> {
    pub shard: u32,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub room_acl_version: i64,
    pub metadata: &'a MessageMetadata,
}

pub(crate) struct OfflineIntent {
    pub subject: String,
    pub nats_msg_id: String,
    pub payload: Vec<u8>,
}

#[derive(Serialize)]
struct OfflineIntentEnvelope<'a> {
    version: u32,
    event_type: &'static str,
    intent_id: SnowflakeId,
    created_at: DateTime<Utc>,
    data: OfflineIntentData<'a>,
}

#[derive(Serialize)]
struct OfflineIntentData<'a> {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    target_user_id: SnowflakeId,
    target_platforms: &'a [String],
    room_acl_version: i64,
    offline_push: OfflinePushData<'a>,
}

#[derive(Serialize)]
struct OfflinePushData<'a> {
    title: &'a str,
    desc: &'a str,
    ex: &'a str,
    ios_push_sound: &'a str,
}

/// Builds one intent target per visible non-sender member with at least one
/// supported platform that has no foreground online connection. Background
/// connections do not suppress offline push.
pub(crate) fn plan_targets(
    visible_members: &[SnowflakeId],
    sender_id: SnowflakeId,
    leases: &[ConnectionLease],
) -> Vec<OfflineTarget> {
    let candidates: BTreeSet<SnowflakeId> = visible_members
        .iter()
        .copied()
        .filter(|user_id| *user_id != sender_id)
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }

    let mut foreground: HashMap<SnowflakeId, BTreeSet<String>> = HashMap::new();
    for lease in leases {
        if lease.background || !candidates.contains(&lease.user_id) {
            continue;
        }
        foreground
            .entry(lease.user_id)
            .or_default()
            .insert(normalize_platform(&lease.platform));
    }

    let mut targets = Vec::new();
    for user_id in candidates {
        let blocked = foreground.get(&user_id);
        let target_platforms: Vec<String> = SUPPORTED_OFFLINE_PLATFORMS
            .iter()
            .filter(|platform| !blocked.is_some_and(|set| set.contains(**platform)))
            .map(|platform| (*platform).to_string())
            .collect();
        if !target_platforms.is_empty() {
            targets.push(OfflineTarget {
                user_id,
                target_platforms,
            });
        }
    }
    targets
}

/// Computes all intent payloads before any publish. This keeps per-target IDs
/// and serialization failures from producing a partially published event.
pub(crate) fn build_intents(
    context: &OfflineIntentContext<'_>,
    targets: &[OfflineTarget],
    ids: &IdGenerator,
    created_at: DateTime<Utc>,
) -> Result<Vec<OfflineIntent>, ()> {
    let default_push = OfflinePushInfo::default();
    let push = context
        .metadata
        .offline_push_info
        .as_ref()
        .unwrap_or(&default_push);
    let mut intents = Vec::with_capacity(targets.len());
    for target in targets {
        if target.target_platforms.is_empty() {
            continue;
        }
        let intent_id = ids.next().map_err(|_| ())?;
        let envelope = OfflineIntentEnvelope {
            version: 1,
            event_type: "notification.offline_push",
            intent_id,
            created_at,
            data: OfflineIntentData {
                message_id: context.message_id,
                room_id: context.room_id,
                room_seq: context.room_seq,
                sender_id: context.sender_id,
                target_user_id: target.user_id,
                target_platforms: &target.target_platforms,
                room_acl_version: context.room_acl_version,
                offline_push: OfflinePushData {
                    title: &push.title,
                    desc: &push.desc,
                    ex: &push.ex,
                    ios_push_sound: &push.ios_push_sound,
                },
            },
        };
        let payload = serde_json::to_vec(&envelope).map_err(|_| ())?;
        intents.push(OfflineIntent {
            subject: notification_intent_subject(context.shard),
            nats_msg_id: notification_intent_msg_id(context.message_id, target.user_id),
            payload,
        });
    }
    Ok(intents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message_metadata::MessageOptions;
    use chrono::TimeZone;
    use serde_json::Value;
    use syncwave_platform::id::IdNamespace;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn lease(user_id: SnowflakeId, platform: &str, background: bool) -> ConnectionLease {
        ConnectionLease {
            connection_id: id(900_000_000_000_000_000 + user_id.get() % 1_000),
            user_id,
            device_id: id(900_000_000_000_000_100),
            session_id: id(900_000_000_000_000_101),
            node_id: "node-a".into(),
            node_generation: id(900_000_000_000_000_102),
            platform: platform.into(),
            background,
        }
    }

    fn metadata() -> MessageMetadata {
        MessageMetadata {
            sender_platform: "win32".into(),
            options: MessageOptions::user_message_defaults(),
            offline_push_info: Some(OfflinePushInfo {
                title: "Title".into(),
                desc: "Desc".into(),
                ex: "ext".into(),
                ios_push_sound: "default".into(),
                ios_badge_count: 77,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn foreground_platforms_are_suppressed_but_background_connections_are_not() {
        let target = id(10);
        let leases = [
            lease(target, "ios", false),
            lease(target, "android", true),
            lease(target, "web", false),
        ];
        let targets = plan_targets(&[target, id(11)], id(11), &leases);
        assert_eq!(
            targets,
            vec![OfflineTarget {
                user_id: target,
                target_platforms: vec!["android".into()],
            }]
        );
    }

    #[test]
    fn all_supported_foreground_platforms_produce_no_target() {
        let target = id(20);
        let leases = [
            lease(target, "android", false),
            lease(target, "ios", false),
            lease(target, "web", false),
        ];
        assert!(plan_targets(&[target], id(99), &leases).is_empty());
    }

    #[test]
    fn sender_is_excluded_and_members_are_deduplicated_in_stable_order() {
        let sender = id(30);
        let offline = id(31);
        let targets = plan_targets(
            &[offline, sender, offline],
            sender,
            &[lease(sender, "ios", false)],
        );
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].user_id, offline);
        assert_eq!(targets[0].target_platforms, vec!["android", "ios", "web"]);
    }

    #[test]
    fn payload_matches_the_frozen_envelope_and_omits_badge_count_and_content() {
        let target = id(41);
        let leases = [lease(target, "ios", false)];
        let targets = plan_targets(&[target], id(40), &leases);
        assert_eq!(targets[0].target_platforms, vec!["android", "web"]);
        let context = OfflineIntentContext {
            shard: 7,
            message_id: id(1_000),
            room_id: id(2_000),
            room_seq: 3,
            sender_id: id(40),
            room_acl_version: 5,
            metadata: &metadata(),
        };
        let ids = IdGenerator::new(IdNamespace::Test, 5).expect("test id generator");
        let created_at = Utc
            .with_ymd_and_hms(2026, 12, 19, 0, 0, 0)
            .single()
            .expect("fixed timestamp");
        let intents = build_intents(&context, &targets, &ids, created_at).expect("intents");
        assert_eq!(intents.len(), 1);
        let intent = &intents[0];
        assert_eq!(intent.subject, "events.notification.intent.7");
        assert_eq!(intent.nats_msg_id, "offline_push:1000:41");

        let envelope: Value = serde_json::from_slice(&intent.payload).expect("envelope JSON");
        assert_eq!(
            sorted_keys(&envelope),
            vec!["created_at", "data", "event_type", "intent_id", "version",]
        );
        assert_eq!(envelope["version"].as_u64(), Some(1));
        assert_eq!(envelope["event_type"], "notification.offline_push");
        assert_eq!(envelope["created_at"], "2026-12-19T00:00:00Z");
        assert!(envelope["intent_id"]
            .as_str()
            .is_some_and(|value| value.parse::<SnowflakeId>().is_ok()));
        assert_eq!(
            sorted_keys(&envelope["data"]),
            vec![
                "message_id",
                "offline_push",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
                "target_platforms",
                "target_user_id",
            ]
        );
        assert_eq!(envelope["data"]["message_id"], "1000");
        assert_eq!(envelope["data"]["room_id"], "2000");
        assert_eq!(envelope["data"]["room_seq"].as_i64(), Some(3));
        assert_eq!(envelope["data"]["sender_id"], "40");
        assert_eq!(envelope["data"]["target_user_id"], "41");
        assert_eq!(
            envelope["data"]["target_platforms"],
            serde_json::json!(["android", "web"])
        );
        assert_eq!(envelope["data"]["room_acl_version"].as_i64(), Some(5));
        assert_eq!(
            sorted_keys(&envelope["data"]["offline_push"]),
            vec!["desc", "ex", "ios_push_sound", "title"]
        );
        assert_eq!(envelope["data"]["offline_push"]["title"], "Title");
        assert_eq!(envelope["data"]["offline_push"]["desc"], "Desc");
        assert_eq!(envelope["data"]["offline_push"]["ex"], "ext");
        assert_eq!(
            envelope["data"]["offline_push"]["ios_push_sound"],
            "default"
        );
        assert!(envelope["data"].get("content").is_none());
        assert!(envelope["data"].get("offline_push_info").is_none());
        assert!(envelope["data"]["offline_push"]
            .get("ios_badge_count")
            .is_none());
    }

    #[test]
    fn absent_offline_push_info_serializes_as_empty_bounded_fields() {
        let target = id(51);
        let context = OfflineIntentContext {
            shard: 0,
            message_id: id(52),
            room_id: id(53),
            room_seq: 1,
            sender_id: id(54),
            room_acl_version: 1,
            metadata: &MessageMetadata {
                offline_push_info: None,
                ..Default::default()
            },
        };
        let ids = IdGenerator::new(IdNamespace::Test, 6).expect("test id generator");
        let intents = build_intents(
            &context,
            &[OfflineTarget {
                user_id: target,
                target_platforms: vec!["android".into()],
            }],
            &ids,
            Utc.with_ymd_and_hms(2026, 12, 19, 0, 0, 0)
                .single()
                .expect("fixed timestamp"),
        )
        .expect("intents");
        let envelope: Value = serde_json::from_slice(&intents[0].payload).expect("envelope JSON");
        assert_eq!(
            envelope["data"]["offline_push"],
            serde_json::json!({
                "title": "",
                "desc": "",
                "ex": "",
                "ios_push_sound": "",
            })
        );
    }

    fn sorted_keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("JSON object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }
}
