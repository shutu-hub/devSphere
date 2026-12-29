use std::env;

use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use syncwave_platform::SafeError;

use crate::signaling::{livekit::IceServer, unix_seconds};

const CREDENTIAL_SECONDS: u64 = 3600;
const INVALID_CONFIG: SafeError = SafeError("invalid_sfu_turn_configuration");

pub(crate) struct TurnConfiguration {
    urls: Vec<String>,
    secret: String,
}

impl TurnConfiguration {
    pub(crate) fn configured(
        media_secret: &str,
        authority_token: &str,
    ) -> Result<Option<Self>, SafeError> {
        let setting = |name| match env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(_) => Err(INVALID_CONFIG),
        };
        Self::from_settings(
            setting("SYNCWAVE_SFU_TURN_URLS")?,
            setting("SYNCWAVE_SFU_TURN_SHARED_SECRET")?,
            media_secret,
            authority_token,
        )
    }

    fn from_settings(
        urls: Option<String>,
        secret: Option<String>,
        media_secret: &str,
        authority_token: &str,
    ) -> Result<Option<Self>, SafeError> {
        let (urls, secret) = match (urls, secret) {
            (None, None) => return Ok(None),
            (Some(urls), Some(secret)) => (urls, secret),
            _ => return Err(INVALID_CONFIG),
        };
        if secret.trim().is_empty() || secret == media_secret || secret == authority_token {
            return Err(INVALID_CONFIG);
        }
        let urls = urls
            .split(',')
            .map(str::trim)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if !urls.iter().all(|value| valid_url(value)) {
            return Err(INVALID_CONFIG);
        }
        Ok(Some(Self { urls, secret }))
    }

    pub(crate) fn issue(
        config: Option<&Self>,
        participant_sid: &str,
    ) -> Result<Vec<IceServer>, SafeError> {
        let Some(config) = config else {
            return Ok(Vec::new());
        };
        let now = unix_seconds().ok_or(SafeError("sfu_invalid_clock"))?;
        Ok(vec![config.issue_at(participant_sid, now)])
    }

    fn issue_at(&self, participant_sid: &str, now: u64) -> IceServer {
        let username = format!(
            "{}:{participant_sid}",
            now.saturating_add(CREDENTIAL_SECONDS)
        );
        let mut mac = Hmac::<Sha1>::new_from_slice(self.secret.as_bytes())
            .expect("HMAC accepts arbitrary key lengths");
        mac.update(username.as_bytes());
        IceServer {
            urls: self.urls.clone(),
            username,
            credential: STANDARD.encode(mac.finalize().into_bytes()),
        }
    }
}

fn valid_url(value: &str) -> bool {
    let Some((scheme, endpoint)) = value.split_once(':') else {
        return false;
    };
    let (authority, query) = endpoint
        .split_once('?')
        .map_or((endpoint, None), |(authority, query)| {
            (authority, Some(query))
        });
    if !matches!(
        (scheme, query),
        ("turn", None | Some("transport=udp" | "transport=tcp"))
            | ("turns", None | Some("transport=tcp"))
    ) || authority.is_empty()
        || authority.contains(['@', '/', '\\', '#', '%'])
        || authority.chars().any(char::is_whitespace)
    {
        return false;
    }
    url::Url::parse(&format!("http://{authority}"))
        .is_ok_and(|url| url.host().is_some() && url.port() != Some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_credential_covers_the_expiry_and_session() {
        let config = TurnConfiguration::from_settings(
            Some(
                "turn:relay.test:3478?transport=udp, turns:relay.test:5349?transport=tcp"
                    .to_owned(),
            ),
            Some("relay-test-key".to_owned()),
            "media",
            "authority",
        )
        .unwrap()
        .unwrap();
        let issued = config.issue_at("PA_test", 1000);
        assert_eq!(issued.urls.len(), 2);
        assert_eq!(issued.username, "4600:PA_test");
        assert_eq!(issued.credential, "2g5AlXTGaUo4W0Dl3S3YHb0ahR8=");
        assert_ne!(
            issued.credential,
            config.issue_at("PA_test", 1001).credential
        );
        assert_ne!(
            issued.credential,
            config.issue_at("PA_other", 1000).credential
        );
    }

    #[test]
    fn rejects_partial_configuration_and_credential_reuse() {
        assert!(
            TurnConfiguration::from_settings(None, None, "media", "authority")
                .unwrap()
                .is_none()
        );
        assert!(TurnConfiguration::from_settings(
            Some("turn:relay.test".to_owned()),
            None,
            "media",
            "authority"
        )
        .is_err());
        for secret in ["", "media", "authority"] {
            assert!(TurnConfiguration::from_settings(
                Some("turn:relay.test".to_owned()),
                Some(secret.to_owned()),
                "media",
                "authority"
            )
            .is_err());
        }
        for url in [
            "turn:relay.test:0",
            "turn:relay.test/path",
            "turn:user@relay.test",
            "turns:relay.test?transport=udp",
            "stun:relay.test",
            "turn://relay.test",
        ] {
            assert!(!valid_url(url), "invalid TURN URL accepted: {url}");
        }
        assert!(valid_url("turn:[::1]:3478?transport=tcp"));
    }
}
