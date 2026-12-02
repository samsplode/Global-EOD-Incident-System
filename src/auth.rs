use std::{
    collections::HashSet,
    time::{SystemTime, UNIX_EPOCH},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};
use axum::{
    Json,
    body::Body,
    extract::State,
    http::{Request, header::AUTHORIZATION},
    middleware::Next,
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use crate::{api_error::ApiError, state::AppState};

const TOKEN_ISSUER: &str = "global-eod-incident-system";
const TOKEN_LIFETIME_SECONDS: u64 = 60 * 60 * 8;
const ACTIVE_ADMIN_EXISTS_QUERY: &str = "
    SELECT EXISTS(
        SELECT 1 FROM sys_user u
        WHERE u.active = TRUE AND (
            EXISTS(
                SELECT 1 FROM sys_user_has_role ur
                JOIN sys_role r ON r.sys_id = ur.role_id
                WHERE ur.user_id = u.sys_id AND r.name = 'platform_admin'
            )
            OR EXISTS(
                SELECT 1 FROM sys_user_has_group ug
                JOIN sys_group_has_role gr ON gr.group_id = ug.group_id
                JOIN sys_role r ON r.sys_id = gr.role_id
                WHERE ug.user_id = u.sys_id AND r.name = 'platform_admin'
            )
        )
    )";

#[derive(Clone, Debug)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub domain_id: Uuid,
    pub display_name: String,
    pub role_ids: HashSet<Uuid>,
    pub role_names: HashSet<String>,
    pub group_ids: HashSet<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Claims {
    sub: String,
    iss: String,
    iat: usize,
    exp: usize,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    username: String,
    password: String,
    #[serde(default = "default_domain")]
    domain: String,
}

fn default_domain() -> String {
    "default".to_owned()
}

#[derive(Serialize)]
pub struct LoginResponse {
    access_token: String,
    token_type: &'static str,
    expires_in: u64,
    user: LoginUser,
}

#[derive(Serialize)]
struct LoginUser {
    sys_id: Uuid,
    display_name: String,
}

#[derive(Serialize)]
pub struct CurrentUser {
    sys_id: Uuid,
    display_name: String,
    roles: Vec<String>,
    groups: Vec<Uuid>,
}

pub async fn login(
    State(state): State<AppState>,
    Json(credentials): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    if credentials.username.trim().is_empty()
        || credentials.password.is_empty()
        || credentials.domain.trim().is_empty()
    {
        return Err(ApiError::bad_request(
            "Username, password, and domain are required",
        ));
    }

    let row = sqlx::query(
        "SELECT u.sys_id, u.display_name, u.password_hash
         FROM sys_user u
         JOIN sys_domain d ON d.sys_id = u.domain_id
         WHERE u.username = $1 AND d.name = $2 AND u.active = TRUE",
    )
    .bind(credentials.username.trim())
    .bind(credentials.domain.trim())
    .fetch_optional(&state.db)
    .await?;

    let Some(row) = row else {
        return Err(ApiError::unauthorized());
    };
    let password_hash: Option<String> = row.try_get("password_hash")?;
    let Some(password_hash) = password_hash else {
        return Err(ApiError::unauthorized());
    };
    if !verify_password(credentials.password, password_hash).await? {
        return Err(ApiError::unauthorized());
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            tracing::error!(%error, "system clock precedes UNIX epoch");
            ApiError::internal()
        })?
        .as_secs();
    let user_id: Uuid = row.try_get("sys_id")?;
    let display_name: String = row.try_get("display_name")?;
    let claims = Claims {
        sub: user_id.to_string(),
        iss: TOKEN_ISSUER.to_owned(),
        iat: now as usize,
        exp: (now + TOKEN_LIFETIME_SECONDS) as usize,
    };
    let token = encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(state.jwt_secret.as_bytes()),
    )
    .map_err(|error| {
        tracing::error!(%error, "JWT signing failed");
        ApiError::internal()
    })?;

    Ok(Json(LoginResponse {
        access_token: token,
        token_type: "Bearer",
        expires_in: TOKEN_LIFETIME_SECONDS,
        user: LoginUser {
            sys_id: user_id,
            display_name,
        },
    }))
}

pub async fn hash_password(password: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|error| {
                tracing::error!(%error, "password hashing failed");
                ApiError::internal()
            })
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "password hashing task failed");
        ApiError::internal()
    })?
}

async fn verify_password(password: String, password_hash: String) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(&password_hash).map_err(|error| {
            tracing::error!(%error, "stored password hash is invalid");
            ApiError::internal()
        })?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "password verification task failed");
        ApiError::internal()
    })?
}

pub async fn authenticate(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let Some(token) = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.strip_prefix("Bearer "))
    else {
        return ApiError::unauthorized().into_response();
    };

    let mut validation = Validation::new(Algorithm::HS256);
    validation.set_issuer(&[TOKEN_ISSUER]);
    let claims = match decode::<Claims>(
        token,
        &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
        &validation,
    ) {
        Ok(token) => token.claims,
        Err(_) => return ApiError::unauthorized().into_response(),
    };
    let Ok(user_id) = Uuid::parse_str(&claims.sub) else {
        return ApiError::unauthorized().into_response();
    };

    match load_auth_user(&state, user_id).await {
        Ok(Some(user)) => {
            request.extensions_mut().insert(user);
            next.run(request).await
        }
        Ok(None) => ApiError::unauthorized().into_response(),
        Err(error) => error.into_response(),
    }
}

async fn load_auth_user(state: &AppState, user_id: Uuid) -> Result<Option<AuthUser>, ApiError> {
    let row = sqlx::query(
        "SELECT sys_id, domain_id, display_name
         FROM sys_user
         WHERE sys_id = $1 AND active = TRUE",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };

    let role_rows = sqlx::query(
        "SELECT r.sys_id, r.name
         FROM sys_user_has_role ur
         JOIN sys_role r ON r.sys_id = ur.role_id
         WHERE ur.user_id = $1
         UNION
         SELECT r.sys_id, r.name
         FROM sys_user_has_group ug
         JOIN sys_group_has_role gr ON gr.group_id = ug.group_id
         JOIN sys_role r ON r.sys_id = gr.role_id
         WHERE ug.user_id = $1",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;
    let role_ids = role_rows
        .iter()
        .map(|row| row.try_get("sys_id"))
        .collect::<Result<HashSet<Uuid>, sqlx::Error>>()?;
    let role_names = role_rows
        .iter()
        .map(|row| row.try_get("name"))
        .collect::<Result<HashSet<String>, sqlx::Error>>()?;
    let group_ids =
        sqlx::query_scalar::<_, Uuid>("SELECT group_id FROM sys_user_has_group WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(&state.db)
            .await?
            .into_iter()
            .collect();

    Ok(Some(AuthUser {
        user_id: row.try_get("sys_id")?,
        domain_id: row.try_get("domain_id")?,
        display_name: row.try_get("display_name")?,
        role_ids,
        role_names,
        group_ids,
    }))
}

pub async fn current_user(axum::Extension(user): axum::Extension<AuthUser>) -> Json<CurrentUser> {
    Json(CurrentUser {
        sys_id: user.user_id,
        display_name: user.display_name,
        roles: user.role_names.into_iter().collect(),
        groups: user.group_ids.into_iter().collect(),
    })
}

pub async fn needs_admin_setup(db: &SqlitePool) -> Result<bool, ApiError> {
    let admin_exists: bool = sqlx::query_scalar(ACTIVE_ADMIN_EXISTS_QUERY)
        .fetch_one(db)
        .await?;
    Ok(!admin_exists)
}

pub async fn create_initial_admin(
    db: &SqlitePool,
    username: String,
    password: String,
) -> Result<(), ApiError> {
    let username = username.trim();
    if !(2..=63).contains(&username.len())
        || !username.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
        || password.chars().count() < 12
    {
        return Err(ApiError::bad_request(
            "Admin username must be 2-63 safe characters and password must contain at least 12 characters",
        ));
    }

    let mut tx = db.begin().await?;
    let admin_exists: bool = sqlx::query_scalar(ACTIVE_ADMIN_EXISTS_QUERY)
        .fetch_one(&mut *tx)
        .await?;
    if admin_exists {
        return Err(ApiError::conflict(
            "An active platform administrator already exists",
        ));
    }

    let existing_user: Option<Uuid> = sqlx::query_scalar(
        "SELECT u.sys_id
         FROM sys_user u
         JOIN sys_domain d ON d.sys_id = u.domain_id
         WHERE d.name = 'default' AND u.username = $1",
    )
    .bind(username)
    .fetch_optional(&mut *tx)
    .await?;
    if existing_user.is_some() {
        return Err(ApiError::conflict(
            "Setup username already belongs to an existing account",
        ));
    }

    let domain_id: Uuid =
        sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::internal())?;
    let role_id: Uuid =
        sqlx::query_scalar("SELECT sys_id FROM sys_role WHERE name = 'platform_admin'")
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::internal())?;
    let password_hash = hash_password(password).await?;
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_user
         (domain_id, username, display_name, password_hash)
         VALUES ($1, $2, $2, $3)
         RETURNING sys_id",
    )
    .bind(domain_id)
    .bind(username)
    .bind(password_hash)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO sys_user_has_role (user_id, role_id) VALUES ($1, $2)")
        .bind(user_id)
        .bind(role_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(user = %user_id, "created initial platform administrator");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::str::FromStr;

    #[tokio::test]
    async fn initial_admin_setup_can_only_succeed_once() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::from_str("sqlite::memory:")
                    .unwrap()
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();

        assert!(needs_admin_setup(&db).await.unwrap());
        create_initial_admin(
            &db,
            "admin".to_owned(),
            "secure-test-password-123".to_owned(),
        )
        .await
        .unwrap();
        assert!(!needs_admin_setup(&db).await.unwrap());
        assert!(
            create_initial_admin(
                &db,
                "second-admin".to_owned(),
                "another-secure-password-123".to_owned(),
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn initial_admin_setup_rejects_weak_passwords() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::from_str("sqlite::memory:")
                    .unwrap()
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();

        let error = create_initial_admin(&db, "admin".to_owned(), "short".to_owned())
            .await
            .unwrap_err();
        assert_eq!(error.status, axum::http::StatusCode::BAD_REQUEST);
        assert!(needs_admin_setup(&db).await.unwrap());
    }
}
