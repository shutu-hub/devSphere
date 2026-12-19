use crate::security;
use reqwest::{redirect::Policy, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use syncwave_platform::{id::SnowflakeId, SafeError};

pub(crate) const MAX_PRESENCE_TARGETS: usize = 1000;
pub(crate) const MAX_ONLINE_PLATFORMS: usize = 64;
const MAX_PRESENCE_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresenceStatus {
    pub user_id: SnowflakeId,
    pub online_platforms: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresenceQueryResponse {
    statuses: Vec<PresenceStatus>,
}

#[derive(Clone)]
pub(crate) struct PresenceClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

impl PresenceClient {
    pub(crate) fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| SafeError("identity_presence_client_failed"))?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            service_token: service_token.to_string(),
        })
    }

    pub(crate) async fn query(
        &self,
        user_ids: &[SnowflakeId],
    ) -> Result<Vec<PresenceStatus>, SafeError> {
        if user_ids.is_empty() {
            return Err(SafeError("presence_state_unavailable"));
        }
        let response = self
            .client
            .post(format!("{}/internal/v1/presence/query", self.base_url))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({ "user_ids": user_ids }))
            .send()
            .await
            .map_err(|_| SafeError("presence_state_unavailable"))?;
        if response.status() != StatusCode::OK {
            return Err(SafeError("presence_state_unavailable"));
        }
        let bytes = read_limited_body(response, MAX_PRESENCE_RESPONSE_BYTES)
            .await
            .map_err(|_| SafeError("presence_state_unavailable"))?;
        let parsed: PresenceQueryResponse =
            serde_json::from_slice(&bytes).map_err(|_| SafeError("presence_state_unavailable"))?;
        validate_response(user_ids, parsed.statuses)
    }
}

async fn read_limited_body(response: Response, limit: usize) -> Result<Vec<u8>, ()> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(());
    }
    let mut bytes = Vec::new();
    let mut response = response;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > limit {
                    return Err(());
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(bytes),
            Err(_) => return Err(()),
        }
    }
}

fn validate_response(
    requested: &[SnowflakeId],
    statuses: Vec<PresenceStatus>,
) -> Result<Vec<PresenceStatus>, SafeError> {
    let requested: HashSet<SnowflakeId> = requested.iter().copied().collect();
    if requested.is_empty() || statuses.len() != requested.len() {
        return Err(SafeError("presence_state_unavailable"));
    }
    let mut by_id: HashMap<SnowflakeId, PresenceStatus> = HashMap::with_capacity(statuses.len());
    for mut status in statuses {
        if !requested.contains(&status.user_id) || by_id.contains_key(&status.user_id) {
            return Err(SafeError("presence_state_unavailable"));
        }
        if status
            .online_platforms
            .iter()
            .any(|platform| !security::valid_platform(platform))
        {
            return Err(SafeError("presence_state_unavailable"));
        }
        status.online_platforms.sort();
        status.online_platforms.dedup();
        if status.online_platforms.len() > MAX_ONLINE_PLATFORMS {
            return Err(SafeError("presence_state_unavailable"));
        }
        by_id.insert(status.user_id, status);
    }
    if by_id.len() != requested.len() {
        return Err(SafeError("presence_state_unavailable"));
    }
    let mut statuses: Vec<PresenceStatus> = by_id.into_values().collect();
    statuses.sort_by_key(|status| status.user_id);
    Ok(statuses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("valid snowflake id")
    }

    #[test]
    fn response_validation_requires_exact_requested_set_and_normalizes_platforms() {
        let a = id(101);
        let b = id(102);
        let statuses = validate_response(
            &[b, a],
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec!["win32".into(), "linux".into(), "win32".into()],
                },
                PresenceStatus {
                    user_id: b,
                    online_platforms: vec![],
                },
            ],
        )
        .expect("valid statuses");
        assert_eq!(
            statuses,
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec!["linux".into(), "win32".into()],
                },
                PresenceStatus {
                    user_id: b,
                    online_platforms: vec![],
                },
            ]
        );

        for invalid in [
            vec![PresenceStatus {
                user_id: a,
                online_platforms: vec![],
            }],
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec![],
                },
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec![],
                },
            ],
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: vec![],
                },
                PresenceStatus {
                    user_id: b,
                    online_platforms: vec!["".into()],
                },
            ],
            vec![
                PresenceStatus {
                    user_id: a,
                    online_platforms: (0..=MAX_ONLINE_PLATFORMS)
                        .map(|index| format!("p{index}"))
                        .collect(),
                },
                PresenceStatus {
                    user_id: b,
                    online_platforms: vec![],
                },
            ],
        ] {
            assert!(validate_response(&[a, b], invalid).is_err());
        }
    }
}
