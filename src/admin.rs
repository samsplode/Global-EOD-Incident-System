use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Row, Sqlite, Transaction, types::Json as SqlJson};
use std::collections::HashSet;
use uuid::Uuid;

use crate::{
    acl::is_platform_admin,
    api_error::ApiError,
    auth::{AuthUser, hash_password},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/roles", get(list_roles))
        .route("/tables", get(list_tables).post(create_table))
        .route(
            "/tables/{table}/fields",
            get(list_table_fields).post(add_table_field),
        )
        .route(
            "/tables/{table}/fields/{field}",
            delete(archive_table_field).patch(set_field_protection),
        )
        .route(
            "/tables/{table}/fields/{field}/restore",
            post(restore_table_field),
        )
        .route("/users", get(list_users).post(create_user))
        .route("/users/{user_id}/roles", post(assign_user_role))
        .route(
            "/users/{user_id}/roles/{role_name}",
            delete(remove_user_role),
        )
        .route("/groups", get(list_groups).post(create_group))
        .route("/groups/{group_id}/members", post(add_group_member))
        .route(
            "/groups/{group_id}/members/{user_id}",
            delete(remove_group_member),
        )
        .route("/groups/{group_id}/roles", post(assign_group_role))
        .route(
            "/groups/{group_id}/roles/{role_name}",
            delete(remove_group_role),
        )
        .route("/acls", get(list_acls).post(create_acl))
        .route("/acls/{acl_id}", delete(remove_acl))
}

#[derive(Serialize)]
struct TableAdminView {
    name: String,
    label: String,
    plural_label: String,
    description: String,
    parent_table: Option<String>,
    is_extendable: bool,
}

#[derive(Deserialize)]
struct CreateTableInput {
    name: String,
    label: String,
    plural_label: String,
    #[serde(default)]
    description: String,
    parent_table: Option<String>,
    #[serde(default = "default_true")]
    is_extendable: bool,
    fields: Vec<CreateTableField>,
}

#[derive(Deserialize)]
struct CreateTableField {
    name: String,
    label: String,
    field_type: String,
    max_length: Option<i32>,
    #[serde(default)]
    mandatory: bool,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    is_protected: bool,
    reference_table: Option<String>,
    #[serde(default)]
    choices: Vec<CreateTableChoice>,
}

#[derive(Deserialize)]
struct CreateTableChoice {
    value: String,
    label: String,
}

#[derive(Serialize)]
struct CreatedTable {
    name: String,
}

#[derive(Serialize)]
struct AdminFieldView {
    sys_id: Uuid,
    owner_table: String,
    name: String,
    label: String,
    field_type: String,
    max_length: Option<i32>,
    mandatory: bool,
    read_only: bool,
    reference_table: Option<String>,
    ordinal: i32,
    is_active: bool,
    is_custom: bool,
    is_protected: bool,
}

#[derive(Deserialize)]
struct SetFieldProtection {
    is_protected: bool,
}

fn default_true() -> bool {
    true
}

async fn list_tables(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
) -> Result<Json<Vec<TableAdminView>>, ApiError> {
    require_admin(&user)?;
    let rows = sqlx::query(
        "SELECT name, label, plural_label, description, parent_table, is_extendable
         FROM sys_table WHERE is_active = TRUE ORDER BY label",
    )
    .fetch_all(&state.db)
    .await?;
    let tables = rows
        .into_iter()
        .map(|row| {
            Ok(TableAdminView {
                name: row.try_get("name")?,
                label: row.try_get("label")?,
                plural_label: row.try_get("plural_label")?,
                description: row.try_get("description")?,
                parent_table: row.try_get("parent_table")?,
                is_extendable: row.try_get("is_extendable")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Json(tables))
}

async fn list_table_fields(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
) -> Result<Json<Vec<AdminFieldView>>, ApiError> {
    require_admin(&user)?;
    ensure_active_table(&state.db, &table).await?;
    let rows = sqlx::query(
        "WITH RECURSIVE hierarchy(name, parent_table, depth) AS (
             SELECT name, parent_table, 0
             FROM sys_table WHERE name = $1 AND is_active = TRUE
             UNION ALL
             SELECT parent.name, parent.parent_table, hierarchy.depth + 1
             FROM sys_table parent
             JOIN hierarchy ON parent.name = hierarchy.parent_table
         )
         SELECT field.sys_id, field.table_name, field.name, field.label,
                field.field_type, field.max_length, field.mandatory,
                field.read_only, field.reference_table, field.ordinal,
                field.is_active, field.is_custom, field.is_protected
         FROM hierarchy
         JOIN sys_field field ON field.table_name = hierarchy.name
         ORDER BY hierarchy.depth DESC, field.ordinal, field.label",
    )
    .bind(&table)
    .fetch_all(&state.db)
    .await?;
    let fields = rows
        .into_iter()
        .map(|row| {
            Ok(AdminFieldView {
                sys_id: row.try_get("sys_id")?,
                owner_table: row.try_get("table_name")?,
                name: row.try_get("name")?,
                label: row.try_get("label")?,
                field_type: row.try_get("field_type")?,
                max_length: row.try_get("max_length")?,
                mandatory: row.try_get("mandatory")?,
                read_only: row.try_get("read_only")?,
                reference_table: row.try_get("reference_table")?,
                ordinal: row.try_get("ordinal")?,
                is_active: row.try_get("is_active")?,
                is_custom: row.try_get("is_custom")?,
                is_protected: row.try_get("is_protected")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Json(fields))
}

async fn add_table_field(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path(table): Path<String>,
    Json(field): Json<CreateTableField>,
) -> Result<(StatusCode, Json<CreatedId>), ApiError> {
    require_admin(&actor)?;
    let mut tx = state.db.begin().await?;
    ensure_active_table_in_tx(&mut tx, &table).await?;
    let mut field_names = load_field_names(&mut tx, &table).await?;
    validate_field_definition(&mut tx, &field, &mut field_names).await?;
    let ordinal: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(ordinal), 0) + 10 FROM sys_field WHERE table_name = $1",
    )
    .bind(&table)
    .fetch_one(&mut *tx)
    .await?;
    let field_id = insert_field_definition(&mut tx, &table, &field, ordinal).await?;
    tx.commit().await?;
    tracing::info!(actor = %actor.user_id, table = %table, field = %field.name, "administrator added table field");
    Ok((StatusCode::CREATED, Json(CreatedId { sys_id: field_id })))
}

async fn archive_table_field(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path((table, field)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let mut tx = state.db.begin().await?;
    ensure_active_table_in_tx(&mut tx, &table).await?;
    let metadata = sqlx::query(
        "SELECT is_custom, is_protected, is_active FROM sys_field
         WHERE table_name = $1 AND name = $2",
    )
    .bind(&table)
    .bind(&field)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let is_custom: bool = metadata.try_get("is_custom")?;
    let is_protected: bool = metadata.try_get("is_protected")?;
    let is_active: bool = metadata.try_get("is_active")?;
    if !is_custom {
        return Err(ApiError::conflict("Built-in fields cannot be archived"));
    }
    if is_protected {
        return Err(ApiError::conflict(
            "Field is protected; remove its protection before archiving",
        ));
    }
    if !is_active {
        return Err(ApiError::conflict("Field is already archived"));
    }
    sqlx::query("UPDATE sys_field SET is_active = FALSE WHERE table_name = $1 AND name = $2")
        .bind(&table)
        .bind(&field)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(actor = %actor.user_id, table = %table, field = %field, "administrator archived table field");
    Ok(StatusCode::NO_CONTENT)
}

async fn set_field_protection(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path((table, field)): Path<(String, String)>,
    Json(input): Json<SetFieldProtection>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    ensure_active_table(&state.db, &table).await?;
    let result = sqlx::query(
        "UPDATE sys_field SET is_protected = $3
         WHERE table_name = $1 AND name = $2 AND is_custom = TRUE",
    )
    .bind(&table)
    .bind(&field)
    .bind(input.is_protected)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sys_field WHERE table_name = $1 AND name = $2)",
        )
        .bind(&table)
        .bind(&field)
        .fetch_one(&state.db)
        .await?;
        if exists {
            return Err(ApiError::conflict(
                "Built-in fields cannot have their deletion protection changed",
            ));
        }
        return Err(ApiError::not_found());
    }
    tracing::info!(actor = %actor.user_id, table = %table, field = %field, protected = input.is_protected, "administrator changed table field protection");
    Ok(StatusCode::NO_CONTENT)
}

async fn restore_table_field(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path((table, field)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    ensure_active_table(&state.db, &table).await?;
    let metadata = sqlx::query(
        "SELECT is_custom, is_active FROM sys_field
         WHERE table_name = $1 AND name = $2",
    )
    .bind(&table)
    .bind(&field)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let is_custom: bool = metadata.try_get("is_custom")?;
    let is_active: bool = metadata.try_get("is_active")?;
    if !is_custom {
        return Err(ApiError::conflict("Built-in fields cannot be restored"));
    }
    if is_active {
        return Err(ApiError::conflict("Field is already active"));
    }
    let inherited_conflict: bool = sqlx::query_scalar(
        "WITH RECURSIVE ancestors(name, parent_table) AS (
             SELECT parent.name, parent.parent_table
             FROM sys_table child
             JOIN sys_table parent ON parent.name = child.parent_table
             WHERE child.name = $1 AND child.is_active = TRUE
             UNION ALL
             SELECT parent.name, parent.parent_table
             FROM sys_table parent
             JOIN ancestors ON parent.name = ancestors.parent_table
         ), descendants(name, parent_table) AS (
             SELECT name, parent_table FROM sys_table
             WHERE name = $1 AND is_active = TRUE
             UNION ALL
             SELECT child.name, child.parent_table
             FROM sys_table child
             JOIN descendants ON child.parent_table = descendants.name
             WHERE child.is_active = TRUE
         )
         SELECT EXISTS(
             SELECT 1 FROM ancestors
             JOIN sys_field field ON field.table_name = ancestors.name
             WHERE field.name = $2 AND field.is_active = TRUE
             UNION ALL
             SELECT 1 FROM descendants
             JOIN sys_field field ON field.table_name = descendants.name
             WHERE descendants.name <> $1 AND field.name = $2 AND field.is_active = TRUE
         )",
    )
    .bind(&table)
    .bind(&field)
    .fetch_one(&state.db)
    .await?;
    if inherited_conflict {
        return Err(ApiError::conflict(
            "An active field with that name now exists in this table's inheritance hierarchy",
        ));
    }
    sqlx::query("UPDATE sys_field SET is_active = TRUE WHERE table_name = $1 AND name = $2")
        .bind(&table)
        .bind(&field)
        .execute(&state.db)
        .await?;
    tracing::info!(actor = %actor.user_id, table = %table, field = %field, "administrator restored table field");
    Ok(StatusCode::NO_CONTENT)
}

async fn create_table(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Json(input): Json<CreateTableInput>,
) -> Result<(StatusCode, Json<CreatedTable>), ApiError> {
    require_admin(&actor)?;
    let name = input.name.trim();
    let label = input.label.trim();
    let plural_label = input.plural_label.trim();
    let description = input.description.trim();
    let parent_table = input
        .parent_table
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    if !valid_table_name(name) {
        return Err(ApiError::bad_request(
            "Table name must be 2-63 lowercase letters, digits, or underscores and start with a letter",
        ));
    }
    if label.is_empty() || plural_label.is_empty() {
        return Err(ApiError::bad_request(
            "Singular and plural table labels are required",
        ));
    }
    if input.fields.is_empty() || input.fields.len() > 128 {
        return Err(ApiError::bad_request(
            "A table must define between 1 and 128 fields",
        ));
    }

    let mut tx = state.db.begin().await?;
    let mut inherited_fields = HashSet::new();
    if let Some(parent_table) = parent_table {
        let extendable: Option<bool> = sqlx::query_scalar(
            "SELECT is_extendable FROM sys_table WHERE name = $1 AND is_active = TRUE",
        )
        .bind(parent_table)
        .fetch_optional(&mut *tx)
        .await?;
        if extendable != Some(true) {
            return Err(ApiError::bad_request(
                "Parent table must exist, be active, and allow extensions",
            ));
        }
        inherited_fields = sqlx::query_scalar(
            "WITH RECURSIVE hierarchy(name, parent_table) AS (
                 SELECT name, parent_table FROM sys_table WHERE name = $1 AND is_active = TRUE
                 UNION ALL
                 SELECT parent.name, parent.parent_table
                 FROM sys_table parent
                 JOIN hierarchy ON parent.name = hierarchy.parent_table
             )
             SELECT field.name
             FROM hierarchy
             JOIN sys_field field ON field.table_name = hierarchy.name",
        )
        .bind(parent_table)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    }

    let mut field_names = inherited_fields;
    for field in &input.fields {
        validate_field_definition(&mut tx, field, &mut field_names).await?;
    }

    let table_insert = sqlx::query(
        "INSERT INTO sys_table (name, label, plural_label, description, parent_table, is_extendable)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(name)
    .bind(label)
    .bind(plural_label)
    .bind(description)
    .bind(parent_table)
    .bind(input.is_extendable)
    .execute(&mut *tx)
    .await;
    if let Err(error) = table_insert {
        if is_unique_violation(&error) {
            return Err(ApiError::conflict("A table with that name already exists"));
        }
        return Err(error.into());
    }

    for (index, field) in input.fields.iter().enumerate() {
        insert_field_definition(&mut tx, name, field, (index as i32 + 1) * 10).await?;
    }
    tx.commit().await?;
    tracing::info!(actor = %actor.user_id, table = name, "administrator created table metadata");
    Ok((
        StatusCode::CREATED,
        Json(CreatedTable {
            name: name.to_owned(),
        }),
    ))
}

async fn ensure_active_table(db: &sqlx::SqlitePool, table: &str) -> Result<(), ApiError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sys_table WHERE name = $1 AND is_active)")
            .bind(table)
            .fetch_one(db)
            .await?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

async fn ensure_active_table_in_tx(
    tx: &mut Transaction<'_, Sqlite>,
    table: &str,
) -> Result<(), ApiError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sys_table WHERE name = $1 AND is_active)")
            .bind(table)
            .fetch_one(&mut **tx)
            .await?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

async fn load_field_names(
    tx: &mut Transaction<'_, Sqlite>,
    table: &str,
) -> Result<HashSet<String>, ApiError> {
    let names: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE hierarchy(name, parent_table) AS (
             SELECT name, parent_table FROM sys_table
             WHERE name = $1 AND is_active = TRUE
             UNION ALL
             SELECT parent.name, parent.parent_table
             FROM sys_table parent
             JOIN hierarchy ON parent.name = hierarchy.parent_table
         )
         SELECT field.name
         FROM hierarchy
         JOIN sys_field field ON field.table_name = hierarchy.name",
    )
    .bind(table)
    .fetch_all(&mut **tx)
    .await?;
    Ok(names.into_iter().collect())
}

async fn validate_field_definition(
    tx: &mut Transaction<'_, Sqlite>,
    field: &CreateTableField,
    field_names: &mut HashSet<String>,
) -> Result<(), ApiError> {
    let field_name = field.name.trim();
    if !valid_table_name(field_name) || field_name.starts_with("sys_") {
        return Err(ApiError::bad_request(
            "Field names must be valid lowercase identifiers and cannot start with sys_",
        ));
    }
    if !field_names.insert(field_name.to_owned()) {
        return Err(ApiError::bad_request(format!(
            "Field '{field_name}' already exists on this table or its parent"
        )));
    }
    if field.label.trim().is_empty() {
        return Err(ApiError::bad_request(format!(
            "Field '{field_name}' requires a label"
        )));
    }
    if field.mandatory && field.read_only {
        return Err(ApiError::bad_request(format!(
            "Required field '{field_name}' cannot be read-only without a default value"
        )));
    }
    if !matches!(
        field.field_type.as_str(),
        "string"
            | "integer"
            | "decimal"
            | "boolean"
            | "uuid"
            | "reference"
            | "choice"
            | "datetime"
            | "date"
            | "json"
            | "journal"
    ) {
        return Err(ApiError::bad_request(format!(
            "Unsupported field type '{}'",
            field.field_type
        )));
    }
    if field
        .max_length
        .is_some_and(|length| !(1..=100_000).contains(&length))
        || (field.max_length.is_some()
            && !matches!(field.field_type.as_str(), "string" | "journal"))
    {
        return Err(ApiError::bad_request(
            "Maximum length is only valid for string or journal fields and must be 1-100000",
        ));
    }
    match (field.field_type.as_str(), field.reference_table.as_deref()) {
        ("reference", Some(reference_table)) if !reference_table.trim().is_empty() => {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM sys_table WHERE name = $1 AND is_active = TRUE)",
            )
            .bind(reference_table.trim())
            .fetch_one(&mut **tx)
            .await?;
            if !exists {
                return Err(ApiError::bad_request(format!(
                    "Reference table '{reference_table}' does not exist or is inactive"
                )));
            }
        }
        ("reference", _) => {
            return Err(ApiError::bad_request(
                "Reference fields require a reference table",
            ));
        }
        (_, Some(_)) => {
            return Err(ApiError::bad_request(
                "Only reference fields can specify a reference table",
            ));
        }
        _ => {}
    }
    if field.field_type == "choice" {
        let mut choice_values = HashSet::new();
        if field.choices.is_empty()
            || field.choices.iter().any(|choice| {
                choice.value.trim().is_empty()
                    || choice.label.trim().is_empty()
                    || !choice_values.insert(choice.value.trim().to_owned())
            })
        {
            return Err(ApiError::bad_request(format!(
                "Choice field '{field_name}' requires unique, non-empty values and labels"
            )));
        }
    } else if !field.choices.is_empty() {
        return Err(ApiError::bad_request(
            "Only choice fields can define choice options",
        ));
    }
    Ok(())
}

async fn insert_field_definition(
    tx: &mut Transaction<'_, Sqlite>,
    table: &str,
    field: &CreateTableField,
    ordinal: i32,
) -> Result<Uuid, ApiError> {
    let field_name = field.name.trim();
    let field_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_field
         (table_name, name, label, field_type, max_length, mandatory, read_only,
          reference_table, choice_list, ordinal, is_active, is_custom, is_protected)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, TRUE, TRUE, $11)
         RETURNING sys_id",
    )
    .bind(table)
    .bind(field_name)
    .bind(field.label.trim())
    .bind(&field.field_type)
    .bind(field.max_length)
    .bind(field.mandatory)
    .bind(field.read_only)
    .bind(field.reference_table.as_deref().map(str::trim))
    .bind((field.field_type == "choice").then(|| format!("{table}_{field_name}")))
    .bind(ordinal)
    .bind(field.is_protected)
    .fetch_one(&mut **tx)
    .await?;
    for (index, choice) in field.choices.iter().enumerate() {
        sqlx::query(
            "INSERT INTO sys_choice (field_id, value, label, ordinal)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(field_id)
        .bind(choice.value.trim())
        .bind(choice.label.trim())
        .bind((index as i32 + 1) * 10)
        .execute(&mut **tx)
        .await?;
    }
    Ok(field_id)
}

#[derive(Serialize)]
struct RoleView {
    sys_id: Uuid,
    name: String,
    description: String,
}

async fn list_roles(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
) -> Result<Json<Vec<RoleView>>, ApiError> {
    require_admin(&user)?;
    let rows = sqlx::query("SELECT sys_id, name, description FROM sys_role ORDER BY name")
        .fetch_all(&state.db)
        .await?;
    let roles = rows
        .into_iter()
        .map(|row| {
            Ok(RoleView {
                sys_id: row.try_get("sys_id")?,
                name: row.try_get("name")?,
                description: row.try_get("description")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Json(roles))
}

#[derive(Serialize)]
struct UserView {
    sys_id: Uuid,
    username: String,
    display_name: String,
    email: Option<String>,
    active: bool,
}

async fn list_users(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
) -> Result<Json<Vec<UserView>>, ApiError> {
    require_admin(&user)?;
    let rows = sqlx::query(
        "SELECT sys_id, username, display_name, email, active
         FROM sys_user WHERE domain_id = $1 ORDER BY username",
    )
    .bind(user.domain_id)
    .fetch_all(&state.db)
    .await?;
    let users = rows
        .into_iter()
        .map(|row| {
            Ok(UserView {
                sys_id: row.try_get("sys_id")?,
                username: row.try_get("username")?,
                display_name: row.try_get("display_name")?,
                email: row.try_get("email")?,
                active: row.try_get("active")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Json(users))
}

#[derive(Deserialize)]
struct CreateUser {
    username: String,
    display_name: String,
    email: Option<String>,
    password: String,
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Serialize)]
struct CreatedId {
    sys_id: Uuid,
}

async fn create_user(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Json(input): Json<CreateUser>,
) -> Result<(StatusCode, Json<CreatedId>), ApiError> {
    require_admin(&actor)?;
    let username = input.username.trim();
    let display_name = input.display_name.trim();
    if !valid_identifier(username) || display_name.is_empty() {
        return Err(ApiError::bad_request(
            "Username must be 2-63 letters, digits, dots, underscores, or hyphens; display name is required",
        ));
    }
    if input.password.chars().count() < 12 {
        return Err(ApiError::bad_request(
            "Passwords must contain at least 12 characters",
        ));
    }
    let password_hash = hash_password(input.password).await?;
    let mut tx = state.db.begin().await?;
    let result = sqlx::query(
        "INSERT INTO sys_user (domain_id, username, display_name, email, password_hash)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING sys_id",
    )
    .bind(actor.domain_id)
    .bind(username)
    .bind(display_name)
    .bind(
        input
            .email
            .as_deref()
            .map(str::trim)
            .filter(|email| !email.is_empty()),
    )
    .bind(password_hash)
    .fetch_one(&mut *tx)
    .await;
    let user_id: Uuid = match result {
        Ok(row) => row.try_get("sys_id")?,
        Err(error) if is_unique_violation(&error) => {
            return Err(ApiError::conflict(
                "A user with that username already exists",
            ));
        }
        Err(error) => return Err(error.into()),
    };

    for role_name in input.roles {
        assign_role_to_user(&mut tx, user_id, actor.domain_id, &role_name).await?;
    }
    tx.commit().await?;
    tracing::info!(actor = %actor.user_id, user = %user_id, "administrator created user");
    Ok((StatusCode::CREATED, Json(CreatedId { sys_id: user_id })))
}

#[derive(Serialize)]
struct GroupView {
    sys_id: Uuid,
    name: String,
    description: String,
    active: bool,
}

async fn list_groups(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
) -> Result<Json<Vec<GroupView>>, ApiError> {
    require_admin(&user)?;
    let rows = sqlx::query(
        "SELECT sys_id, name, description, active
         FROM sys_group WHERE domain_id = $1 ORDER BY name",
    )
    .bind(user.domain_id)
    .fetch_all(&state.db)
    .await?;
    let groups = rows
        .into_iter()
        .map(|row| {
            Ok(GroupView {
                sys_id: row.try_get("sys_id")?,
                name: row.try_get("name")?,
                description: row.try_get("description")?,
                active: row.try_get("active")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Json(groups))
}

#[derive(Deserialize)]
struct CreateGroup {
    name: String,
    #[serde(default)]
    description: String,
}

async fn create_group(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Json(input): Json<CreateGroup>,
) -> Result<(StatusCode, Json<CreatedId>), ApiError> {
    require_admin(&actor)?;
    let name = input.name.trim();
    if !valid_table_name(name) {
        return Err(ApiError::bad_request(
            "Group name must be 2-63 lowercase letters, digits, or underscores and start with a letter",
        ));
    }
    let result = sqlx::query(
        "INSERT INTO sys_group (domain_id, name, description)
         VALUES ($1, $2, $3) RETURNING sys_id",
    )
    .bind(actor.domain_id)
    .bind(name)
    .bind(input.description.trim())
    .fetch_one(&state.db)
    .await;
    let row = match result {
        Ok(row) => row,
        Err(error) if is_unique_violation(&error) => {
            return Err(ApiError::conflict("A group with that name already exists"));
        }
        Err(error) => return Err(error.into()),
    };
    let group_id: Uuid = row.try_get("sys_id")?;
    tracing::info!(actor = %actor.user_id, group = %group_id, "administrator created group");
    Ok((StatusCode::CREATED, Json(CreatedId { sys_id: group_id })))
}

#[derive(Deserialize)]
struct RoleAssignment {
    role_name: String,
}

#[derive(Deserialize)]
struct GroupMember {
    user_id: Uuid,
}

async fn assign_user_role(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path(user_id): Path<Uuid>,
    Json(input): Json<RoleAssignment>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let mut tx = state.db.begin().await?;
    assign_role_to_user(&mut tx, user_id, actor.domain_id, &input.role_name).await?;
    tx.commit().await?;
    tracing::info!(actor = %actor.user_id, user = %user_id, role = %input.role_name, "administrator assigned user role");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_user_role(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path((user_id, role_name)): Path<(Uuid, String)>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let result = sqlx::query(
        "DELETE FROM sys_user_has_role
         WHERE user_id = $1
           AND EXISTS (
               SELECT 1 FROM sys_user u
               WHERE u.sys_id = sys_user_has_role.user_id AND u.domain_id = $2
           )
           AND EXISTS (
               SELECT 1 FROM sys_role r
               WHERE r.sys_id = sys_user_has_role.role_id AND r.name = $3
           )",
    )
    .bind(user_id)
    .bind(actor.domain_id)
    .bind(role_name)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(actor = %actor.user_id, user = %user_id, "administrator removed user role");
    Ok(StatusCode::NO_CONTENT)
}

async fn add_group_member(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path(group_id): Path<Uuid>,
    Json(input): Json<GroupMember>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let result = sqlx::query(
        "INSERT INTO sys_user_has_group (user_id, group_id, domain_id)
         SELECT u.sys_id, g.sys_id, $3
         FROM sys_user u, sys_group g
         WHERE u.sys_id = $1 AND g.sys_id = $2
           AND u.domain_id = $3 AND g.domain_id = $3
         ON CONFLICT (user_id, group_id) DO NOTHING",
    )
    .bind(input.user_id)
    .bind(group_id)
    .bind(actor.domain_id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(actor = %actor.user_id, group = %group_id, user = %input.user_id, "administrator added group member");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_group_member(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path((group_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let result = sqlx::query(
        "DELETE FROM sys_user_has_group
         WHERE user_id = $1 AND group_id = $2 AND domain_id = $3",
    )
    .bind(user_id)
    .bind(group_id)
    .bind(actor.domain_id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(actor = %actor.user_id, group = %group_id, user = %user_id, "administrator removed group member");
    Ok(StatusCode::NO_CONTENT)
}

async fn assign_group_role(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path(group_id): Path<Uuid>,
    Json(input): Json<RoleAssignment>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let role_id: Option<Uuid> = sqlx::query_scalar("SELECT sys_id FROM sys_role WHERE name = $1")
        .bind(input.role_name.trim())
        .fetch_optional(&state.db)
        .await?;
    let Some(role_id) = role_id else {
        return Err(ApiError::bad_request("Unknown role"));
    };
    let result = sqlx::query(
        "INSERT INTO sys_group_has_role (group_id, role_id)
         SELECT sys_id, $2 FROM sys_group
         WHERE sys_id = $1 AND domain_id = $3
         ON CONFLICT (group_id, role_id) DO NOTHING",
    )
    .bind(group_id)
    .bind(role_id)
    .bind(actor.domain_id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        let group_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sys_group WHERE sys_id = $1 AND domain_id = $2)",
        )
        .bind(group_id)
        .bind(actor.domain_id)
        .fetch_one(&state.db)
        .await?;
        if !group_exists {
            return Err(ApiError::not_found());
        }
    }
    tracing::info!(actor = %actor.user_id, group = %group_id, role = %input.role_name, "administrator assigned group role");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_group_role(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path((group_id, role_name)): Path<(Uuid, String)>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let result = sqlx::query(
        "DELETE FROM sys_group_has_role
         WHERE group_id = $1
           AND EXISTS (
               SELECT 1 FROM sys_group g
               WHERE g.sys_id = sys_group_has_role.group_id AND g.domain_id = $2
           )
           AND EXISTS (
               SELECT 1 FROM sys_role r
               WHERE r.sys_id = sys_group_has_role.role_id AND r.name = $3
           )",
    )
    .bind(group_id)
    .bind(actor.domain_id)
    .bind(role_name)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(actor = %actor.user_id, group = %group_id, "administrator removed group role");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct AclView {
    sys_id: Uuid,
    table_name: String,
    field_name: Option<String>,
    operation: String,
    effect: String,
    role_name: Option<String>,
    group_name: Option<String>,
    condition: Value,
}

async fn list_acls(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
) -> Result<Json<Vec<AclView>>, ApiError> {
    require_admin(&user)?;
    let rows = sqlx::query(
        "SELECT a.sys_id, a.table_name, a.field_name, a.operation, a.effect,
                r.name AS role_name, g.name AS group_name, a.condition
         FROM sys_acl a
         LEFT JOIN sys_role r ON r.sys_id = a.role_id
         LEFT JOIN sys_group g ON g.sys_id = a.group_id
         ORDER BY a.table_name, (a.field_name IS NOT NULL), a.field_name, a.operation",
    )
    .fetch_all(&state.db)
    .await?;
    let acls = rows
        .into_iter()
        .map(|row| {
            let SqlJson(condition) = row.try_get::<SqlJson<Value>, _>("condition")?;
            Ok(AclView {
                sys_id: row.try_get("sys_id")?,
                table_name: row.try_get("table_name")?,
                field_name: row.try_get("field_name")?,
                operation: row.try_get("operation")?,
                effect: row.try_get("effect")?,
                role_name: row.try_get("role_name")?,
                group_name: row.try_get("group_name")?,
                condition,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Json(acls))
}

#[derive(Deserialize)]
struct CreateAcl {
    table_name: String,
    field_name: Option<String>,
    operation: String,
    effect: String,
    role_name: Option<String>,
    group_id: Option<Uuid>,
    #[serde(default = "empty_condition")]
    condition: Value,
}

fn empty_condition() -> Value {
    Value::Object(serde_json::Map::new())
}

async fn create_acl(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Json(input): Json<CreateAcl>,
) -> Result<(StatusCode, Json<CreatedId>), ApiError> {
    require_admin(&actor)?;
    if !matches!(
        input.operation.as_str(),
        "create" | "read" | "update" | "delete"
    ) || !matches!(input.effect.as_str(), "allow" | "deny")
    {
        return Err(ApiError::bad_request("Invalid ACL operation or effect"));
    }
    if input.role_name.is_some() == input.group_id.is_some() {
        return Err(ApiError::bad_request(
            "Specify exactly one role_name or group_id",
        ));
    }
    let Some(condition) = input.condition.as_object() else {
        return Err(ApiError::bad_request("ACL condition must be a JSON object"));
    };
    if condition
        .values()
        .any(|value| matches!(value, Value::Array(_) | Value::Object(_)))
    {
        return Err(ApiError::bad_request(
            "ACL condition values must be JSON scalars",
        ));
    }

    let table_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sys_table WHERE name = $1 AND is_active)")
            .bind(&input.table_name)
            .fetch_one(&state.db)
            .await?;
    if !table_exists {
        return Err(ApiError::bad_request("Unknown or inactive table"));
    }
    if let Some(field_name) = &input.field_name {
        let field_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                 SELECT 1 FROM sys_field
                 WHERE table_name = $1 AND name = $2 AND is_active = TRUE
             )",
        )
        .bind(&input.table_name)
        .bind(field_name)
        .fetch_one(&state.db)
        .await?;
        if !field_exists {
            return Err(ApiError::bad_request(
                "Field ACLs require an active field defined directly on the table",
            ));
        }
    }
    let role_id = match input.role_name.as_deref() {
        Some(role_name) => {
            let role_id: Option<Uuid> =
                sqlx::query_scalar("SELECT sys_id FROM sys_role WHERE name = $1")
                    .bind(role_name.trim())
                    .fetch_optional(&state.db)
                    .await?;
            if role_id.is_none() {
                return Err(ApiError::bad_request("Unknown role"));
            }
            role_id
        }
        None => None,
    };
    if let Some(group_id) = input.group_id {
        let group_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sys_group WHERE sys_id = $1 AND domain_id = $2)",
        )
        .bind(group_id)
        .bind(actor.domain_id)
        .fetch_one(&state.db)
        .await?;
        if !group_exists {
            return Err(ApiError::bad_request(
                "ACL groups must belong to the administrator's domain",
            ));
        }
    }

    let row = sqlx::query(
        "INSERT INTO sys_acl
         (table_name, field_name, operation, role_id, group_id, effect, condition)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING sys_id",
    )
    .bind(input.table_name)
    .bind(input.field_name)
    .bind(input.operation)
    .bind(role_id)
    .bind(input.group_id)
    .bind(input.effect)
    .bind(SqlJson(input.condition))
    .fetch_one(&state.db)
    .await?;
    let acl_id: Uuid = row.try_get("sys_id")?;
    tracing::info!(actor = %actor.user_id, acl = %acl_id, "administrator created ACL");
    Ok((StatusCode::CREATED, Json(CreatedId { sys_id: acl_id })))
}

async fn remove_acl(
    State(state): State<AppState>,
    axum::Extension(actor): axum::Extension<AuthUser>,
    Path(acl_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let result = sqlx::query("DELETE FROM sys_acl WHERE sys_id = $1")
        .bind(acl_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(actor = %actor.user_id, acl = %acl_id, "administrator removed ACL");
    Ok(StatusCode::NO_CONTENT)
}

async fn assign_role_to_user(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    user_id: Uuid,
    domain_id: Uuid,
    role_name: &str,
) -> Result<(), ApiError> {
    let role_id: Option<Uuid> = sqlx::query_scalar("SELECT sys_id FROM sys_role WHERE name = $1")
        .bind(role_name.trim())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(role_id) = role_id else {
        return Err(ApiError::bad_request("Unknown role"));
    };
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sys_user WHERE sys_id = $1 AND domain_id = $2)",
    )
    .bind(user_id)
    .bind(domain_id)
    .fetch_one(&mut **tx)
    .await?;
    if !exists {
        return Err(ApiError::not_found());
    }
    sqlx::query(
        "INSERT INTO sys_user_has_role (user_id, role_id)
         VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(role_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn require_admin(user: &AuthUser) -> Result<(), ApiError> {
    if is_platform_admin(user) {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

fn valid_identifier(value: &str) -> bool {
    (2..=63).contains(&value.len())
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

fn valid_table_name(value: &str) -> bool {
    (2..=63).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|database_error| database_error.code())
        .is_some_and(|code| code == "2067" || code == "1555")
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{
        SqlitePool,
        sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    };
    use std::str::FromStr;

    fn field(name: &str, field_type: &str) -> CreateTableField {
        CreateTableField {
            name: name.to_owned(),
            label: name.to_owned(),
            field_type: field_type.to_owned(),
            max_length: None,
            mandatory: false,
            read_only: false,
            is_protected: false,
            reference_table: None,
            choices: Vec::new(),
        }
    }

    #[tokio::test]
    async fn create_table_supports_independent_and_child_tables() {
        let db: SqlitePool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::from_str("sqlite::memory:")
                    .unwrap()
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        let domain_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        let actor = AuthUser {
            user_id: Uuid::new_v4(),
            domain_id,
            display_name: "Test administrator".to_owned(),
            role_ids: HashSet::new(),
            role_names: HashSet::from(["platform_admin".to_owned()]),
            group_ids: HashSet::new(),
        };
        let state = State(crate::state::AppState::new(
            db.clone(),
            "test-secret".to_owned(),
        ));

        let mut status_field = field("status", "choice");
        status_field.choices = vec![
            CreateTableChoice {
                value: "active".to_owned(),
                label: "Active".to_owned(),
            },
            CreateTableChoice {
                value: "retired".to_owned(),
                label: "Retired".to_owned(),
            },
        ];
        let base = CreateTableInput {
            name: "u_asset".to_owned(),
            label: "Asset".to_owned(),
            plural_label: "Assets".to_owned(),
            description: String::new(),
            parent_table: None,
            is_extendable: true,
            fields: vec![field("asset_tag", "string"), status_field],
        };
        let (status, Json(created)) =
            create_table(state.clone(), axum::Extension(actor.clone()), Json(base))
                .await
                .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created.name, "u_asset");
        let choice_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sys_choice c
             JOIN sys_field f ON f.sys_id = c.field_id
             WHERE f.table_name = 'u_asset' AND f.name = 'status'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(choice_count, 2);

        let mut reference = field("owner", "reference");
        reference.reference_table = Some("user".to_owned());
        let child = CreateTableInput {
            name: "u_laptop".to_owned(),
            label: "Laptop".to_owned(),
            plural_label: "Laptops".to_owned(),
            description: String::new(),
            parent_table: Some("u_asset".to_owned()),
            is_extendable: false,
            fields: vec![reference],
        };
        let (child_status, Json(created_child)) =
            create_table(state.clone(), axum::Extension(actor.clone()), Json(child))
                .await
                .unwrap();
        assert_eq!(child_status, StatusCode::CREATED);
        assert_eq!(created_child.name, "u_laptop");
        let inherited_field_count: i64 = sqlx::query_scalar(
            "WITH RECURSIVE hierarchy(name, parent_table) AS (
                 SELECT name, parent_table FROM sys_table WHERE name = 'u_laptop'
                 UNION ALL
                 SELECT parent.name, parent.parent_table
                 FROM sys_table parent
                 JOIN hierarchy ON parent.name = hierarchy.parent_table
             )
             SELECT COUNT(*) FROM hierarchy
             JOIN sys_field field ON field.table_name = hierarchy.name",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(inherited_field_count, 3);

        let mut protected_field = field("u_extra", "string");
        protected_field.is_protected = true;
        let (field_status, _) = add_table_field(
            state.clone(),
            axum::Extension(actor.clone()),
            Path("u_asset".to_owned()),
            Json(protected_field),
        )
        .await
        .unwrap();
        assert_eq!(field_status, StatusCode::CREATED);
        assert!(
            archive_table_field(
                state.clone(),
                axum::Extension(actor.clone()),
                Path(("u_asset".to_owned(), "u_extra".to_owned())),
            )
            .await
            .is_err()
        );
        set_field_protection(
            state.clone(),
            axum::Extension(actor.clone()),
            Path(("u_asset".to_owned(), "u_extra".to_owned())),
            Json(SetFieldProtection {
                is_protected: false,
            }),
        )
        .await
        .unwrap();
        let preserved_data = serde_json::json!({"u_extra": "retained value"});
        sqlx::query(
            "INSERT INTO sys_record (table_name, domain_id, data)
             VALUES ('u_asset', $1, $2)",
        )
        .bind(domain_id)
        .bind(SqlJson(preserved_data.clone()))
        .execute(&db)
        .await
        .unwrap();
        archive_table_field(
            state.clone(),
            axum::Extension(actor.clone()),
            Path(("u_asset".to_owned(), "u_extra".to_owned())),
        )
        .await
        .unwrap();
        let stored_data: SqlJson<Value> =
            sqlx::query_scalar("SELECT data FROM sys_record WHERE table_name = 'u_asset'")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(stored_data.0, preserved_data);
        let archived_field_is_active: bool = sqlx::query_scalar(
            "SELECT is_active FROM sys_field WHERE table_name = 'u_asset' AND name = 'u_extra'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(!archived_field_is_active);
        assert!(
            add_table_field(
                state.clone(),
                axum::Extension(actor.clone()),
                Path("u_asset".to_owned()),
                Json(field("u_extra", "string")),
            )
            .await
            .is_err()
        );
        restore_table_field(
            state.clone(),
            axum::Extension(actor.clone()),
            Path(("u_asset".to_owned(), "u_extra".to_owned())),
        )
        .await
        .unwrap();

        let mut duplicate = field("asset_tag", "string");
        duplicate.label = "Duplicate Asset Tag".to_owned();
        let invalid_child = CreateTableInput {
            name: "u_invalid_asset".to_owned(),
            label: "Invalid Asset".to_owned(),
            plural_label: "Invalid Assets".to_owned(),
            description: String::new(),
            parent_table: Some("u_asset".to_owned()),
            is_extendable: false,
            fields: vec![duplicate],
        };
        assert!(
            create_table(state, axum::Extension(actor), Json(invalid_child))
                .await
                .is_err()
        );
        let invalid_table_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sys_table WHERE name = 'u_invalid_asset')",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(!invalid_table_exists);
    }
}
