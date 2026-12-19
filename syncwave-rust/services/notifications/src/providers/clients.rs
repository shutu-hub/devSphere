//! Provider client registry for tasks 9.7/9.8.

use super::{
    config::ProviderSettings,
    delivery::{DeliveryOutcome, ProviderMessage, PROVIDER_NOT_CONFIGURED, PROVIDER_REJECTED},
    fcm::FcmClient,
    getui::GetuiClient,
    jpush::JpushClient,
};
use reqwest::redirect::Policy;
use std::time::Duration;
use syncwave_platform::SafeError;

pub struct ProviderClients {
    fcm: Option<FcmClient>,
    getui: Option<GetuiClient>,
    jpush: Option<JpushClient>,
}

impl ProviderClients {
    pub(crate) async fn connect(
        settings: &ProviderSettings,
        timeout: Duration,
    ) -> Result<Self, SafeError> {
        let http = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(timeout)
            .timeout(timeout)
            .build()
            .map_err(|_| SafeError("notifications_provider_client_build_failed"))?;
        let fcm = match &settings.fcm {
            Some(config) => {
                Some(FcmClient::connect(config, settings.ios.clone(), http.clone()).await?)
            }
            None => None,
        };
        let getui = settings
            .getui
            .as_ref()
            .map(|config| GetuiClient::new(config, settings.ios.clone(), http.clone()));
        let jpush = settings
            .jpush
            .as_ref()
            .map(|config| JpushClient::new(config, settings.ios.clone(), http.clone()));
        Ok(Self { fcm, getui, jpush })
    }

    pub fn provider_names(&self) -> Vec<&'static str> {
        let mut names = Vec::with_capacity(3);
        if self.fcm.is_some() {
            names.push("fcm");
        }
        if self.getui.is_some() {
            names.push("getui");
        }
        if self.jpush.is_some() {
            names.push("jpush");
        }
        names
    }

    pub fn is_configured(&self, provider: &str) -> bool {
        match provider {
            "fcm" => self.fcm.is_some(),
            "getui" => self.getui.is_some(),
            "jpush" => self.jpush.is_some(),
            _ => false,
        }
    }

    pub async fn send(&self, provider: &str, message: &ProviderMessage) -> DeliveryOutcome {
        if !super::known(provider) {
            return DeliveryOutcome::permanent(PROVIDER_NOT_CONFIGURED, Some("unknown"));
        }
        if !super::supports_platform(provider, &message.platform) {
            return DeliveryOutcome::permanent(PROVIDER_REJECTED, Some("platform_unsupported"));
        }
        match provider {
            "fcm" => match &self.fcm {
                Some(client) => client.send(message).await,
                None => DeliveryOutcome::permanent(PROVIDER_NOT_CONFIGURED, Some("fcm")),
            },
            "getui" => match &self.getui {
                Some(client) => client.send(message).await,
                None => DeliveryOutcome::permanent(PROVIDER_NOT_CONFIGURED, Some("getui")),
            },
            "jpush" => match &self.jpush {
                Some(client) => client.send(message).await,
                None => DeliveryOutcome::permanent(PROVIDER_NOT_CONFIGURED, Some("jpush")),
            },
            _ => DeliveryOutcome::permanent(PROVIDER_NOT_CONFIGURED, Some("unknown")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{DeliveryClass, ProviderSettings};
    use std::time::Duration;

    fn message(platform: &str) -> ProviderMessage {
        ProviderMessage {
            token: "opaque-token".into(),
            platform: platform.into(),
            title: "title".into(),
            body: "body".into(),
            ex: "ex".into(),
            ios_push_sound: "default".into(),
            badge: None,
            intent_id: "1".parse().unwrap(),
            task_id: "2".parse().unwrap(),
        }
    }

    #[tokio::test]
    async fn unsupported_provider_or_platform_fails_closed_before_delivery() {
        let settings = ProviderSettings::load(|_| None).expect("no providers");
        let clients = ProviderClients::connect(&settings, Duration::from_secs(1))
            .await
            .expect("empty provider registry");
        assert!(clients.provider_names().is_empty());
        assert!(!clients.is_configured("fcm"));

        let unsupported = clients.send("jpush", &message("web")).await;
        assert_eq!(unsupported.class, DeliveryClass::Permanent);
        assert_eq!(unsupported.error_code, Some("provider_rejected"));

        let unconfigured = clients.send("fcm", &message("ios")).await;
        assert_eq!(unconfigured.class, DeliveryClass::Permanent);
        assert_eq!(unconfigured.error_code, Some("provider_not_configured"));

        let unknown = clients.send("apns", &message("ios")).await;
        assert_eq!(unknown.class, DeliveryClass::Permanent);
        assert_eq!(unknown.error_code, Some("provider_not_configured"));
    }
}
