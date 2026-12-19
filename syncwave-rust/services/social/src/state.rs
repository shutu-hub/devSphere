use crate::{
    config::SocialSettings,
    cursors::CursorCodec,
    files::{FileGrantSigner, FilesClient},
    identity::IdentityClient,
    relationships::RelationshipsClient,
};
use sqlx::PgPool;
use std::sync::Arc;
use syncwave_platform::{
    health::Dependencies,
    id::{IdGenerator, IdNamespace},
    telemetry::Metrics,
    SafeError,
};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub id_generator: IdGenerator,
    pub identity: IdentityClient,
    pub relationships: RelationshipsClient,
    pub files: FilesClient,
    pub file_grants: FileGrantSigner,
    pub cursors: CursorCodec,
    pub files_caller_token: String,
    pub metrics: Arc<Metrics>,
}

impl AppState {
    pub fn from_env(deps: Arc<Dependencies>) -> Result<Self, SafeError> {
        let settings = SocialSettings::from_env()?;
        let id_generator = IdGenerator::new(IdNamespace::Social, settings.snowflake_instance_id)
            .map_err(|_| SafeError("social_invalid_snowflake_instance_id"))?;
        Self::assemble(deps, settings, id_generator)
    }

    pub fn assemble(
        deps: Arc<Dependencies>,
        settings: SocialSettings,
        id_generator: IdGenerator,
    ) -> Result<Self, SafeError> {
        let pool = deps
            .postgres
            .clone()
            .ok_or(SafeError("social_requires_postgres"))?;
        let identity = IdentityClient::new(
            &settings.identity_internal_url,
            &settings.identity_service_token,
        )?;
        let relationships = RelationshipsClient::new(
            &settings.collaboration_internal_url,
            &settings.collaboration_service_token,
        )?;
        let files = FilesClient::new(&settings.files_internal_url, &settings.files_service_token)?;
        Ok(Self {
            pool,
            id_generator,
            identity,
            relationships,
            files,
            file_grants: FileGrantSigner::new(&settings.files_read_grant_secret),
            cursors: CursorCodec::new(&settings.cursor_secret),
            files_caller_token: settings.files_caller_token,
            metrics: Arc::new(Metrics::default()),
        })
    }

    pub fn with_metrics(mut self, metrics: Arc<Metrics>) -> Self {
        self.metrics = metrics;
        self
    }
}
