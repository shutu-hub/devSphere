use crate::lease::ConnectionLease;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use syncwave_platform::id::SnowflakeId;

pub(crate) const MAX_PRESENCE_TARGETS: usize = 1000;
pub(crate) const MAX_ONLINE_PLATFORMS: usize = 64;

/// Normalizes the externally visible platform string with the same rule as
/// Identity's session projection and the v5 `sender_platform` contract.
pub(crate) fn normalize_platform(raw: &str) -> String {
    if valid_platform(raw) {
        raw.to_owned()
    } else {
        "unknown".to_owned()
    }
}

pub(crate) fn valid_platform(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.chars().count() <= 32
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresenceStatus {
    pub user_id: SnowflakeId,
    pub online_platforms: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresenceQueryRequest {
    pub user_ids: Vec<SnowflakeId>,
}

#[derive(Serialize)]
pub(crate) struct PresenceQueryResponse {
    pub statuses: Vec<PresenceStatus>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotificationTargetQuery {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotificationTargetsRequest {
    pub targets: Vec<NotificationTargetQuery>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NotificationTargetResult {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
    pub online: bool,
    pub foreground: bool,
}

#[derive(Serialize)]
pub(crate) struct NotificationTargetsResponse {
    pub targets: Vec<NotificationTargetResult>,
}

pub(crate) fn project_notification_targets(
    queries: &[NotificationTargetQuery],
    leases: &[ConnectionLease],
) -> Vec<NotificationTargetResult> {
    queries
        .iter()
        .map(|query| {
            let platform = normalize_platform(&query.platform);
            let mut online = false;
            let mut foreground = false;
            for lease in leases {
                if lease.user_id == query.user_id
                    && lease.device_id == query.device_id
                    && lease.session_id == query.session_id
                    && normalize_platform(&lease.platform) == platform
                {
                    online = true;
                    if !lease.background {
                        foreground = true;
                    }
                }
            }
            NotificationTargetResult {
                user_id: query.user_id,
                device_id: query.device_id,
                session_id: query.session_id,
                platform: query.platform.clone(),
                online,
                foreground,
            }
        })
        .collect()
}

/// Projects effective connection leases into the public online-platform
/// contract: every requested user appears once, platforms are normalized,
/// deduplicated and sorted by Unicode code point, and each user is capped at
/// 64 platforms.
pub(crate) fn aggregate_presence(
    targets: &[ConnectionLease],
    user_ids: &[SnowflakeId],
) -> Vec<PresenceStatus> {
    let mut users: HashMap<SnowflakeId, BTreeSet<String>> = HashMap::new();
    for user_id in user_ids {
        users.entry(*user_id).or_default();
    }
    for target in targets {
        if let Some(platforms) = users.get_mut(&target.user_id) {
            platforms.insert(normalize_platform(&target.platform));
        }
    }
    let mut ordered: Vec<SnowflakeId> = users.keys().copied().collect();
    ordered.sort();
    ordered
        .into_iter()
        .map(|user_id| {
            let mut online_platforms: Vec<String> = users
                .remove(&user_id)
                .unwrap_or_default()
                .into_iter()
                .collect();
            online_platforms.truncate(MAX_ONLINE_PLATFORMS);
            PresenceStatus {
                user_id,
                online_platforms,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("valid snowflake id")
    }

    fn lease(user_id: SnowflakeId, platform: &str) -> ConnectionLease {
        ConnectionLease {
            connection_id: id(900_000_000_000_000_000 + user_id.get() % 1_000),
            user_id,
            device_id: id(900_000_000_000_000_100),
            session_id: id(900_000_000_000_000_101),
            node_id: "node-a".into(),
            node_generation: id(900_000_000_000_000_102),
            platform: platform.to_owned(),
            background: false,
        }
    }

    #[test]
    fn platform_normalization_matches_identity_rules() {
        assert_eq!(normalize_platform(""), "unknown");
        assert_eq!(normalize_platform(&"x".repeat(33)), "unknown");
        assert_eq!(normalize_platform("win32"), "win32");
        let max = "😀".repeat(32);
        assert_eq!(normalize_platform(&max), max);
    }

    #[test]
    fn aggregation_dedupes_sorts_caps_and_keeps_offline_users() {
        let a = id(101);
        let b = id(102);
        let c = id(103);
        let targets = vec![
            lease(b, "web"),
            lease(b, "win32"),
            lease(b, "web"),
            lease(a, "linux"),
            lease(c, ""),
        ];
        let statuses = aggregate_presence(&targets, &[c, a, b]);
        assert_eq!(
            statuses,
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec!["linux".into()],
                },
                PresenceStatus {
                    user_id: b,
                    online_platforms: vec!["web".into(), "win32".into()],
                },
                PresenceStatus {
                    user_id: c,
                    online_platforms: vec!["unknown".into()],
                },
            ]
        );
        assert_eq!(
            aggregate_presence(&[], &[b, a]),
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec![],
                },
                PresenceStatus {
                    user_id: b,
                    online_platforms: vec![],
                },
            ]
        );
        let many = (0..=MAX_ONLINE_PLATFORMS)
            .map(|index| lease(a, &format!("platform-{index:02}")))
            .collect::<Vec<_>>();
        let statuses = aggregate_presence(&many, &[a]);
        assert_eq!(statuses[0].online_platforms.len(), MAX_ONLINE_PLATFORMS);
        assert_eq!(statuses[0].online_platforms[0], "platform-00");
        assert_eq!(statuses[0].online_platforms[63], "platform-63");
    }

    #[test]
    fn notification_targets_match_exact_session_device_and_platform() {
        let user = id(201);
        let other_user = id(202);
        let device = id(900_000_000_000_000_100);
        let session = id(900_000_000_000_000_101);
        let other_session = id(900_000_000_000_000_103);
        let mut background = lease(user, "android");
        background.background = true;
        let mut other = lease(other_user, "web");
        other.session_id = other_session;
        other.device_id = id(900_000_000_000_000_104);
        let leases = vec![lease(user, "ios"), background, other];
        let query = |user_id: SnowflakeId, platform: &str, session_id: SnowflakeId| {
            NotificationTargetQuery {
                user_id,
                device_id: device,
                session_id,
                platform: platform.into(),
            }
        };
        let results = project_notification_targets(
            &[
                query(user, "ios", session),
                query(user, "android", session),
                query(user, "web", session),
                query(user, "ios", other_session),
                query(other_user, "web", session),
            ],
            &leases,
        );
        assert!(results[0].online);
        assert!(results[0].foreground);
        assert!(results[1].online);
        assert!(!results[1].foreground);
        assert!(!results[2].online);
        assert!(!results[2].foreground);
        assert!(!results[3].online);
        assert!(!results[4].online, "other device/session must not match");
        assert!(!results[4].foreground);
    }
}
