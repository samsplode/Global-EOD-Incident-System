#![recursion_limit = "512"]

mod acl;
mod admin;
mod api_error;
mod auth;
mod mcp;
mod records;
mod state;
mod sync;

use std::{
    env, fs,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::Path,
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware,
    routing::{get, post},
};
use rand::{RngCore, rngs::OsRng};
use serde::Serialize;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use tokio::{net::TcpListener, task::JoinHandle};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

use crate::state::AppState;

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    database: &'static str,
}

/// A locally hosted API backed by a migrated SQLite database.
pub struct EmbeddedApi {
    base_url: String,
    state: AppState,
    _server: JoinHandle<()>,
}

impl EmbeddedApi {
    /// Opens or creates `db_path`, applies migrations, and serves the API on loopback.
    pub async fn start(db_path: &Path) -> Result<EmbeddedApi, String> {
        Self::start_inner(db_path, None).await
    }

    /// Opens `db_path`, migrating an existing database from `legacy_db_path` if needed.
    pub async fn start_with_legacy_database(
        db_path: &Path,
        legacy_db_path: &Path,
    ) -> Result<EmbeddedApi, String> {
        Self::start_inner(db_path, Some(legacy_db_path)).await
    }

    async fn start_inner(
        db_path: &Path,
        legacy_db_path: Option<&Path>,
    ) -> Result<EmbeddedApi, String> {
        if let Some(legacy_db_path) = legacy_db_path {
            migrate_legacy_database(db_path, legacy_db_path).await?;
        }
        let db = open_database(db_path).await?;
        let state = AppState::new(db, jwt_secret_from_env()?);
        let listener = TcpListener::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)))
            .await
            .map_err(|error| format!("Could not bind embedded API: {error}"))?;
        let base_url = format!(
            "http://{}",
            listener
                .local_addr()
                .map_err(|error| format!("Could not read embedded API address: {error}"))?
        );
        let app = api_router(state.clone(), CorsLayer::new());
        let server = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                tracing::error!(%error, "embedded API server stopped");
            }
        });
        Ok(EmbeddedApi {
            base_url,
            state,
            _server: server,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn needs_admin_setup(&self) -> Result<bool, String> {
        auth::needs_admin_setup(&self.state.db)
            .await
            .map_err(|error| error.message)
    }

    pub async fn create_initial_admin(
        &self,
        username: String,
        password: String,
    ) -> Result<(), String> {
        auth::create_initial_admin(&self.state.db, username, password)
            .await
            .map_err(|error| error.message)
    }
}

/// Runs the standalone server using `DATABASE_PATH`, `JWT_SECRET`, and `BIND_ADDRESS`.
pub async fn run_standalone() -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init()
        .map_err(|error| error.to_string())?;

    let db = open_configured_database().await?;
    let setup_needed = auth::needs_admin_setup(&db)
        .await
        .map_err(|error| error.message)?;
    if setup_needed {
        let username = env::var("BOOTSTRAP_ADMIN_USERNAME")
            .map_err(|_| "No platform administrator exists. Set BOOTSTRAP_ADMIN_USERNAME and BOOTSTRAP_ADMIN_PASSWORD for first startup.".to_owned())?;
        let password = env::var("BOOTSTRAP_ADMIN_PASSWORD")
            .map_err(|_| "No platform administrator exists. Set BOOTSTRAP_ADMIN_USERNAME and BOOTSTRAP_ADMIN_PASSWORD for first startup.".to_owned())?;
        auth::create_initial_admin(&db, username, password)
            .await
            .map_err(|error| error.message)?;
    }

    let bind_address: SocketAddr = env::var("BIND_ADDRESS")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()
        .map_err(|error| format!("Invalid BIND_ADDRESS: {error}"))?;
    let state = AppState::new(db, jwt_secret_from_env()?);
    let allowed_origins = env::var("CORS_ALLOWED_ORIGINS").unwrap_or_default();
    let cors = api_cors_layer(&allowed_origins)?;
    let listener = TcpListener::bind(bind_address)
        .await
        .map_err(|error| format!("Could not bind API: {error}"))?;
    tracing::info!(address = %listener.local_addr().map_err(|e| e.to_string())?, "API listening");
    axum::serve(listener, api_router(state, cors))
        .await
        .map_err(|error| format!("API server failed: {error}"))
}

fn api_router(state: AppState, cors: CorsLayer) -> Router {
    let protected_api = Router::new()
        .route("/auth/me", get(auth::current_user))
        .merge(records::router())
        .merge(sync::router())
        .nest("/admin", admin::router())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::authenticate,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/api/v1/auth/login", post(auth::login))
        .nest("/api/v1", protected_api)
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .layer(DefaultBodyLimit::max(2_000_000))
        .with_state(state)
}

fn api_cors_layer(configured_origins: &str) -> Result<CorsLayer, String> {
    let mut origins = Vec::new();
    for origin in configured_origins
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let Some((scheme, authority)) = origin.split_once("://") else {
            return Err(format!(
                "Invalid CORS origin '{origin}'. Use an HTTP(S) origin."
            ));
        };
        if !matches!(scheme, "http" | "https")
            || authority.is_empty()
            || authority
                .chars()
                .any(|character| matches!(character, '/' | '?' | '#' | '@' | '*'))
        {
            return Err(format!(
                "Invalid CORS origin '{origin}'. Use an HTTP(S) origin without a path."
            ));
        }
        origins.push(
            HeaderValue::try_from(origin)
                .map_err(|error| format!("Invalid CORS origin '{origin}': {error}"))?,
        );
    }

    let cors = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("idempotency-key"),
        ])
        .max_age(Duration::from_secs(3600));
    if origins.is_empty() {
        Ok(cors)
    } else {
        Ok(cors.allow_origin(origins))
    }
}

/// Starts the MCP stdio server against the configured local SQLite database.
///
/// The MCP adapter authenticates once through the REST login route and sends
/// every tool/resource operation through the same authenticated API router.
pub async fn run_mcp_stdio() -> Result<(), String> {
    let db = open_configured_database().await?;
    let state = AppState::new(db, jwt_secret_from_env()?);
    let app = api_router(state, CorsLayer::new());
    let username = env::var("GLOBAL_EOD_MCP_USERNAME")
        .map_err(|_| "Set GLOBAL_EOD_MCP_USERNAME for MCP authentication.".to_owned())?;
    let password = env::var("GLOBAL_EOD_MCP_PASSWORD")
        .map_err(|_| "Set GLOBAL_EOD_MCP_PASSWORD for MCP authentication.".to_owned())?;
    mcp::run_stdio(app, username, password).await
}

async fn open_configured_database() -> Result<SqlitePool, String> {
    if let Some(path) = env::var_os("DATABASE_PATH") {
        return open_database(Path::new(&path)).await;
    }
    let path = Path::new("data/global_eod_incident_system.sqlite3");
    migrate_legacy_database(path, Path::new("data/snowclone.sqlite3")).await?;
    open_database(path).await
}

/// Creates an online SQLite snapshot at the new location without modifying the legacy file.
pub async fn migrate_legacy_database(new_path: &Path, legacy_path: &Path) -> Result<(), String> {
    if new_path == legacy_path || new_path.exists() || !legacy_path.exists() {
        return Ok(());
    }
    if let Some(parent) = new_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create database migration directory: {error}"))?;
    }

    let file_name = new_path
        .file_name()
        .ok_or_else(|| "New database path must have a filename.".to_owned())?
        .to_string_lossy();
    let temporary_path =
        new_path.with_file_name(format!("{file_name}.migration-{}.tmp", Uuid::new_v4()));
    let options = SqliteConnectOptions::new()
        .filename(legacy_path)
        .create_if_missing(false)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(30));
    let legacy_db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(|error| format!("Could not open legacy database for migration: {error}"))?;
    let snapshot = sqlx::query("VACUUM INTO $1")
        .bind(temporary_path.to_string_lossy().as_ref())
        .execute(&legacy_db)
        .await;
    legacy_db.close().await;
    if let Err(error) = snapshot {
        let _ = fs::remove_file(&temporary_path);
        return Err(format!("Could not snapshot the legacy database: {error}"));
    }
    if new_path.exists() {
        fs::remove_file(&temporary_path)
            .map_err(|error| format!("Could not remove temporary database snapshot: {error}"))?;
        return Ok(());
    }
    fs::rename(&temporary_path, new_path)
        .map_err(|error| format!("Could not install migrated database: {error}"))?;
    tracing::info!(
        legacy_path = %legacy_path.display(),
        new_path = %new_path.display(),
        "migrated legacy database to renamed application location"
    );
    Ok(())
}

async fn open_database(db_path: &Path) -> Result<SqlitePool, String> {
    if let Some(parent) = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create SQLite database directory: {error}"))?;
    }
    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5));
    let db = SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await
        .map_err(|error| format!("Could not open SQLite database: {error}"))?;
    sqlx::migrate!()
        .run(&db)
        .await
        .map_err(|error| format!("Could not migrate SQLite database: {error}"))?;
    Ok(db)
}

fn jwt_secret_from_env() -> Result<String, String> {
    match env::var("JWT_SECRET") {
        Ok(secret) if secret.as_bytes().len() >= 32 => Ok(secret),
        Ok(_) => Err("JWT_SECRET must contain at least 32 bytes".to_owned()),
        Err(env::VarError::NotPresent) => {
            let mut secret = [0_u8; 32];
            OsRng.fill_bytes(&mut secret);
            Ok(secret.iter().map(|byte| format!("{byte:02x}")).collect())
        }
        Err(error) => Err(format!("Could not read JWT_SECRET: {error}")),
    }
}

async fn health(State(state): State<AppState>) -> (StatusCode, Json<HealthResponse>) {
    match sqlx::query("SELECT 1").execute(&state.db).await {
        Ok(_) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                database: "ok",
            }),
        ),
        Err(error) => {
            tracing::error!(%error, "database health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: "degraded",
                    database: "unavailable",
                }),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::str::FromStr;

    #[test]
    fn cors_configuration_requires_exact_http_origins() {
        assert!(api_cors_layer("https://web.example.com, http://localhost:5173").is_ok());
        assert!(api_cors_layer("").is_ok());
        assert!(api_cors_layer("*").is_err());
        assert!(api_cors_layer("https://web.example.com/path").is_err());
        assert!(api_cors_layer("ftp://web.example.com").is_err());
    }

    #[tokio::test]
    async fn sqlite_migrations_seed_metadata_roles_groups_and_acls() {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();

        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&db)
            .await
            .unwrap();
        let table_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_table")
            .fetch_one(&db)
            .await
            .unwrap();
        let role_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_role")
            .fetch_one(&db)
            .await
            .unwrap();
        let group_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_group")
            .fetch_one(&db)
            .await
            .unwrap();
        let acl_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_acl")
            .fetch_one(&db)
            .await
            .unwrap();
        let choices_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_choice")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(foreign_keys, 1);
        assert_eq!(table_count, 9);
        assert_eq!(role_count, 4);
        assert_eq!(group_count, 2);
        assert!(acl_count > 0);
        assert_eq!(choices_count, 11);
        let _router = api_router(
            AppState::new(
                db.clone(),
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            ),
            CorsLayer::new(),
        );
        db.close().await;
    }

    #[tokio::test]
    async fn legacy_database_migration_preserves_data_and_source_file() {
        let directory = env::temp_dir().join(format!("global-eod-migration-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let legacy_path = directory.join("snowclone.sqlite3");
        let new_path = directory.join("global_eod_incident_system.sqlite3");
        let legacy_db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&legacy_path)
                    .create_if_missing(true)
                    .journal_mode(SqliteJournalMode::Wal),
            )
            .await
            .unwrap();
        sqlx::query("CREATE TABLE preserved_data (value TEXT NOT NULL)")
            .execute(&legacy_db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO preserved_data (value) VALUES ('keep me')")
            .execute(&legacy_db)
            .await
            .unwrap();

        migrate_legacy_database(&new_path, &legacy_path)
            .await
            .unwrap();

        let migrated_db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&new_path)
                    .create_if_missing(false),
            )
            .await
            .unwrap();
        let value: String = sqlx::query_scalar("SELECT value FROM preserved_data LIMIT 1")
            .fetch_one(&migrated_db)
            .await
            .unwrap();
        assert_eq!(value, "keep me");
        assert!(legacy_path.exists());
        migrated_db.close().await;
        legacy_db.close().await;
        fs::remove_dir_all(directory).unwrap();
    }
}
