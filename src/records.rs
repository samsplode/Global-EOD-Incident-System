use std::collections::{BTreeMap, HashMap, HashSet};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Row, SqlitePool, sqlite::SqliteRow, types::Json as SqlJson};
use uuid::Uuid;

use crate::{
    acl::{
        AccessPolicy, can_read_field, ensure_access, field_write_allowed, filter_readable_fields,
        is_platform_admin, load_policy,
    },
    api_error::ApiError,
    auth::AuthUser,
    state::AppState,
    sync::{RecordOperation, append_record_change},
};

const MAX_PAGE_SIZE: u32 = 100;
const DEFAULT_PAGE_SIZE: u32 = 50;
const MAX_CSV_BYTES: usize = 1_048_576;
const MAX_CSV_ROWS: usize = 1_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tables", get(list_tables))
        .route("/tables/{table}/schema", get(get_table_schema))
        .route("/tables/{table}/records/query", post(query_records))
        .route(
            "/tables/{table}/records",
            get(list_records).post(create_record),
        )
        .route("/tables/{table}/records/page", get(list_record_page))
        .route(
            "/tables/{table}/records/{record_id}",
            get(get_record).patch(update_record).delete(delete_record),
        )
        .route("/tables/{table}/import/csv", post(import_csv))
}

#[derive(Clone, Debug)]
pub(crate) struct FieldDef {
    sys_id: Uuid,
    name: String,
    label: String,
    field_type: String,
    max_length: Option<i32>,
    mandatory: bool,
    read_only: bool,
    default_value: Option<Value>,
    reference_table: Option<String>,
}

#[derive(Serialize)]
struct TableView {
    name: String,
    label: String,
    plural_label: String,
    description: String,
    can_create: bool,
    can_read: bool,
}

#[derive(Serialize)]
struct FieldView {
    name: String,
    label: String,
    field_type: String,
    max_length: Option<i32>,
    mandatory: bool,
    read_only: bool,
    default_value: Option<Value>,
    reference_table: Option<String>,
    choices: Vec<ChoiceView>,
    can_create: bool,
    can_read: bool,
    can_update: bool,
}

#[derive(Serialize)]
struct ChoiceView {
    value: String,
    label: String,
}

#[derive(Serialize)]
struct TableSchema {
    name: String,
    label: String,
    plural_label: String,
    description: String,
    fields: Vec<FieldView>,
    can_create: bool,
    can_read: bool,
    can_update: bool,
    can_delete: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct RecordView {
    sys_id: Uuid,
    data: Value,
    sys_created_on: DateTime<Utc>,
    sys_created_by: Option<Uuid>,
    sys_updated_on: DateTime<Utc>,
    sys_updated_by: Option<Uuid>,
    sys_mod_count: i32,
}

#[derive(Serialize)]
struct RecordPage {
    records: Vec<RecordView>,
    next_offset: Option<u32>,
}

#[derive(Deserialize)]
struct ListQuery {
    limit: Option<u32>,
    offset: Option<u32>,
    sort_by: Option<String>,
    sort_direction: Option<String>,
}

#[derive(Deserialize)]
struct TypedRecordFilter {
    field: String,
    operator: String,
    value: Value,
}

#[derive(Deserialize)]
struct TypedRecordQuery {
    filters: Option<Vec<TypedRecordFilter>>,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Serialize)]
struct TypedRecordQueryResponse {
    assumptions: Vec<String>,
    filters_applied: usize,
    matched_count: usize,
    records: Vec<RecordView>,
    next_offset: Option<u32>,
}

#[derive(Serialize)]
struct ImportResult {
    imported: usize,
    sys_ids: Vec<Uuid>,
}

async fn list_tables(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
) -> Result<Json<Vec<TableView>>, ApiError> {
    let rows = sqlx::query(
        "SELECT name, label, plural_label, description
         FROM sys_table WHERE is_active = TRUE ORDER BY label",
    )
    .fetch_all(&state.db)
    .await?;
    let mut tables = Vec::new();
    for row in rows {
        let name: String = row.try_get("name")?;
        let read = load_policy(&state.db, &name, "read", None).await?;
        let create = load_policy(&state.db, &name, "create", None).await?;
        let can_read = is_platform_admin(&user) || read.has_applicable_allow(&user);
        let can_create = is_platform_admin(&user) || create.has_applicable_allow(&user);
        if can_read || can_create {
            tables.push(TableView {
                name,
                label: row.try_get("label")?,
                plural_label: row.try_get("plural_label")?,
                description: row.try_get("description")?,
                can_create,
                can_read,
            });
        }
    }
    Ok(Json(tables))
}

async fn get_table_schema(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
) -> Result<Json<TableSchema>, ApiError> {
    let table_row = get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let read = load_policy(&state.db, &table, "read", None).await?;
    let create = load_policy(&state.db, &table, "create", None).await?;
    let update = load_policy(&state.db, &table, "update", None).await?;
    let delete = load_policy(&state.db, &table, "delete", None).await?;
    let can_read = is_platform_admin(&user) || read.has_applicable_allow(&user);
    let can_create = is_platform_admin(&user) || create.has_applicable_allow(&user);
    let can_update = is_platform_admin(&user) || update.has_applicable_allow(&user);
    let can_delete = is_platform_admin(&user) || delete.has_applicable_allow(&user);
    if !can_read && !can_create {
        return Err(ApiError::forbidden());
    }

    let mut field_views = Vec::new();
    for field in fields.values() {
        let field_read = load_policy(&state.db, &table, "read", Some(&field.name)).await?;
        let field_create = load_policy(&state.db, &table, "create", Some(&field.name)).await?;
        let field_update = load_policy(&state.db, &table, "update", Some(&field.name)).await?;
        let field_can_read = can_read_field(&read, Some(&field_read), &user, &Value::Null);
        let field_can_create = can_read_field(&create, Some(&field_create), &user, &Value::Null);
        let field_can_update = can_read_field(&update, Some(&field_update), &user, &Value::Null);
        if !is_platform_admin(&user) && !field_can_read && !field_can_create {
            continue;
        }
        let choices = if field.field_type == "choice" {
            sqlx::query(
                "SELECT value, label FROM sys_choice
                 WHERE field_id = $1 AND active = TRUE ORDER BY ordinal, label",
            )
            .bind(field.sys_id)
            .fetch_all(&state.db)
            .await?
            .into_iter()
            .map(|row| {
                Ok(ChoiceView {
                    value: row.try_get("value")?,
                    label: row.try_get("label")?,
                })
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?
        } else {
            Vec::new()
        };
        field_views.push(FieldView {
            name: field.name.clone(),
            label: field.label.clone(),
            field_type: field.field_type.clone(),
            max_length: field.max_length,
            mandatory: field.mandatory,
            read_only: field.read_only,
            default_value: field.default_value.clone(),
            reference_table: field.reference_table.clone(),
            choices,
            can_create: can_create && field_can_create && !field.read_only,
            can_read: can_read && field_can_read,
            can_update: can_update && field_can_update && !field.read_only,
        });
    }
    Ok(Json(TableSchema {
        name: table_row.try_get("name")?,
        label: table_row.try_get("label")?,
        plural_label: table_row.try_get("plural_label")?,
        description: table_row.try_get("description")?,
        fields: field_views,
        can_create,
        can_read,
        can_update,
        can_delete,
    }))
}

async fn list_records(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<RecordView>>, ApiError> {
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let table_policy = load_policy(&state.db, &table, "read", None).await?;
    if !is_platform_admin(&user) && !table_policy.has_applicable_allow(&user) {
        return Err(ApiError::forbidden());
    }

    let limit = query
        .limit
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE) as i64;
    let offset = query.offset.unwrap_or_default().min(100_000) as i64;
    let rows = sqlx::query(
        "SELECT sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                sys_updated_by, sys_mod_count
         FROM sys_record
         WHERE table_name = $1 AND domain_id = $2
         ORDER BY sys_created_on DESC, sys_id
         LIMIT $3 OFFSET $4",
    )
    .bind(&table)
    .bind(user.domain_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    let field_policies = load_field_policies(&state.db, &table, "read", &fields).await?;
    let mut records = Vec::new();
    for row in rows {
        let record = record_from_row(row)?;
        if !table_policy.allows(&user, &record.data) {
            continue;
        }
        records.push(redact_record(record, &table_policy, &field_policies, &user));
    }
    Ok(Json(records))
}

async fn list_record_page(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
    Query(query): Query<ListQuery>,
) -> Result<Json<RecordPage>, ApiError> {
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let table_policy = load_policy(&state.db, &table, "read", None).await?;
    if !is_platform_admin(&user) && !table_policy.has_applicable_allow(&user) {
        return Err(ApiError::forbidden());
    }

    Ok(Json(
        fetch_record_page(&state.db, &user, &table, query, &table_policy, &fields).await?,
    ))
}

async fn fetch_record_page(
    db: &SqlitePool,
    user: &AuthUser,
    table: &str,
    query: ListQuery,
    table_policy: &AccessPolicy,
    fields: &BTreeMap<String, FieldDef>,
) -> Result<RecordPage, ApiError> {
    let limit = query.limit.unwrap_or(MAX_PAGE_SIZE).clamp(1, MAX_PAGE_SIZE) as usize;
    let mut scan_offset = query.offset.unwrap_or_default().min(100_000);
    let field_policies = load_field_policies(db, table, "read", fields).await?;
    let order_by = match query.sort_by.as_deref() {
        Some(field_name) => {
            if !fields.contains_key(field_name) {
                return Err(ApiError::bad_request("Unknown sort field"));
            }
            if !is_platform_admin(user)
                && !can_read_field(
                    table_policy,
                    field_policies.get(field_name),
                    user,
                    &Value::Null,
                )
            {
                return Err(ApiError::forbidden());
            }
            let direction = match query.sort_direction.as_deref().unwrap_or("asc") {
                "asc" => "ASC",
                "desc" => "DESC",
                _ => {
                    return Err(ApiError::bad_request(
                        "Sort direction must be 'asc' or 'desc'",
                    ));
                }
            };
            format!("json_extract(data, '$.\"{field_name}\"') {direction}, sys_id ASC")
        }
        None if query.sort_direction.is_some() => {
            return Err(ApiError::bad_request(
                "A sort direction requires a sort field",
            ));
        }
        None => "sys_created_on DESC, sys_id ASC".to_owned(),
    };
    let mut records = Vec::with_capacity(limit);
    let mut next_offset = None;

    loop {
        if scan_offset >= 100_000 {
            break;
        }
        let sql = format!(
            "SELECT sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                    sys_updated_by, sys_mod_count
             FROM sys_record
             WHERE table_name = $1 AND domain_id = $2
             ORDER BY {order_by}
             LIMIT $3 OFFSET $4"
        );
        let rows = sqlx::query(&sql)
            .bind(table)
            .bind(user.domain_id)
            .bind(limit as i64)
            .bind(scan_offset as i64)
            .fetch_all(db)
            .await?;
        if rows.is_empty() {
            break;
        }
        let rows_read = rows.len();

        for (index, row) in rows.into_iter().enumerate() {
            let record = record_from_row(row)?;
            if !table_policy.allows(user, &record.data) {
                continue;
            }
            if records.len() == limit {
                next_offset = scan_offset
                    .checked_add(index as u32)
                    .filter(|offset| *offset <= 100_000);
                break;
            }
            records.push(redact_record(record, table_policy, &field_policies, user));
        }

        if next_offset.is_some() || rows_read < limit {
            break;
        }
        scan_offset = scan_offset.saturating_add(rows_read as u32);
    }

    Ok(RecordPage {
        records,
        next_offset,
    })
}

async fn query_records(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
    Json(query): Json<TypedRecordQuery>,
) -> Result<Json<TypedRecordQueryResponse>, ApiError> {
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let table_policy = load_policy(&state.db, &table, "read", None).await?;
    if !is_platform_admin(&user) && !table_policy.has_applicable_allow(&user) {
        return Err(ApiError::forbidden());
    }
    let field_policies = load_field_policies(&state.db, &table, "read", &fields).await?;

    let mut assumptions = vec![
        "Filters are combined with AND semantics.".to_owned(),
        "String values are exact except for contains, which is case-sensitive.".to_owned(),
        "Only table, record, domain, and field-readable data is returned.".to_owned(),
    ];
    let filters = query.filters.unwrap_or_default();
    if filters.len() > 32 {
        return Err(ApiError::bad_request(
            "A typed query supports at most 32 filters",
        ));
    }

    let mut validated_filters = Vec::with_capacity(filters.len());
    for filter in filters {
        let field = fields
            .get(&filter.field)
            .ok_or_else(|| ApiError::bad_request(format!("Unknown field '{}'", filter.field)))?;
        if !is_platform_admin(&user)
            && !can_read_field(
                &table_policy,
                field_policies.get(&field.name),
                &user,
                &Value::Null,
            )
        {
            return Err(ApiError::forbidden());
        }
        if !matches!(
            filter.operator.as_str(),
            "eq" | "ne" | "contains" | "gt" | "gte" | "lt" | "lte" | "in"
        ) {
            return Err(ApiError::bad_request(format!(
                "Unsupported query operator '{}'",
                filter.operator
            )));
        }
        if matches!(filter.operator.as_str(), "contains") && field.field_type != "string" {
            return Err(ApiError::bad_request(
                "The contains operator requires a string field",
            ));
        }
        if matches!(filter.operator.as_str(), "in") {
            let values = filter
                .value
                .as_array()
                .ok_or_else(|| ApiError::bad_request("The in operator requires an array"))?;
            for value in values {
                validate_field_value(&state.db, field, value, user.domain_id).await?;
            }
        } else {
            validate_field_value(&state.db, field, &filter.value, user.domain_id).await?;
        }
        validated_filters.push(filter);
    }

    let limit = query.limit.unwrap_or(100).clamp(1, 100) as usize;
    let offset = query.offset.unwrap_or_default().min(100_000) as usize;
    let rows = sqlx::query(
        "SELECT sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                sys_updated_by, sys_mod_count
         FROM sys_record
         WHERE table_name = $1 AND domain_id = $2
         ORDER BY sys_created_on DESC, sys_id
         LIMIT 100000",
    )
    .bind(&table)
    .bind(user.domain_id)
    .fetch_all(&state.db)
    .await?;

    let mut matched = Vec::new();
    for row in rows {
        let record = record_from_row(row)?;
        if !table_policy.allows(&user, &record.data) {
            continue;
        }
        if validated_filters
            .iter()
            .all(|filter| typed_filter_matches(&record.data, filter))
        {
            matched.push(redact_record(record, &table_policy, &field_policies, &user));
        }
    }

    let matched_count = matched.len();
    let page = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .collect::<Vec<_>>();
    let next_offset = if offset.saturating_add(page.len()) < matched_count {
        Some((offset.saturating_add(page.len())).min(100_000) as u32)
    } else {
        None
    };
    assumptions.push(format!(
        "Matched {} ACL-visible record(s); returned up to {} record(s).",
        matched_count, limit
    ));

    Ok(Json(TypedRecordQueryResponse {
        assumptions,
        filters_applied: validated_filters.len(),
        matched_count,
        records: page,
        next_offset,
    }))
}

fn typed_filter_matches(record: &Value, filter: &TypedRecordFilter) -> bool {
    let Some(actual) = record
        .get("data")
        .and_then(|data| data.get(&filter.field))
        .or_else(|| record.get(&filter.field))
    else {
        return false;
    };
    match filter.operator.as_str() {
        "eq" => actual == &filter.value,
        "ne" => actual != &filter.value,
        "contains" => actual
            .as_str()
            .zip(filter.value.as_str())
            .is_some_and(|(actual, expected)| actual.contains(expected)),
        "gt" => compare_values(actual, &filter.value)
            .is_some_and(|ordering| ordering == std::cmp::Ordering::Greater),
        "gte" => compare_values(actual, &filter.value)
            .is_some_and(|ordering| ordering != std::cmp::Ordering::Less),
        "lt" => compare_values(actual, &filter.value)
            .is_some_and(|ordering| ordering == std::cmp::Ordering::Less),
        "lte" => compare_values(actual, &filter.value)
            .is_some_and(|ordering| ordering != std::cmp::Ordering::Greater),
        "in" => filter
            .value
            .as_array()
            .is_some_and(|values| values.iter().any(|value| actual == value)),
        _ => false,
    }
}

fn compare_values(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
    if let (Some(left), Some(right)) = (left.as_i64(), right.as_i64()) {
        return Some(left.cmp(&right));
    }
    if let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) {
        return left.partial_cmp(&right);
    }
    if let (Some(left), Some(right)) = (left.as_str(), right.as_str()) {
        return Some(left.cmp(right));
    }
    None
}

async fn get_record(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path((table, record_id)): Path<(String, Uuid)>,
) -> Result<Json<RecordView>, ApiError> {
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let row = fetch_record(&state.db, &table, record_id, user.domain_id).await?;
    let record = record_from_row(row)?;
    let table_policy = load_policy(&state.db, &table, "read", None).await?;
    ensure_access(&table_policy, &user, &record.data)?;
    let field_policies = load_field_policies(&state.db, &table, "read", &fields).await?;
    Ok(Json(redact_record(
        record,
        &table_policy,
        &field_policies,
        &user,
    )))
}

async fn create_record(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Result<(StatusCode, Json<RecordView>), ApiError> {
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let supplied_fields = input_object_keys(&input)?;
    let mut data = input;
    apply_defaults(&mut data, &fields)?;
    let table_policy = load_policy(&state.db, &table, "create", None).await?;
    ensure_access(&table_policy, &user, &data)?;
    check_write_fields(
        &state,
        &table,
        "create",
        &supplied_fields,
        &fields,
        &table_policy,
        &user,
        &data,
    )
    .await?;
    validate_record(&state.db, &data, &fields, user.domain_id).await?;

    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let request_hash = serde_json::to_string(&data)
        .map_err(|_| ApiError::bad_request("Record payload could not be encoded"))?;

    if let Some(key) = idempotency_key.as_deref() {
        if key.len() > 128
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(ApiError::bad_request(
                "Idempotency-Key must contain 1 to 128 ASCII letters, digits, '-' or '_'",
            ));
        }
        let existing: Option<(String, Uuid)> = sqlx::query_as(
            "SELECT request_hash, record_id FROM sys_create_idempotency
             WHERE domain_id = $1 AND user_id = $2 AND table_name = $3
               AND idempotency_key = $4",
        )
        .bind(user.domain_id)
        .bind(user.user_id)
        .bind(&table)
        .bind(key)
        .fetch_optional(&state.db)
        .await?;
        if let Some((saved_hash, record_id)) = existing {
            if saved_hash != request_hash {
                return Err(ApiError::conflict(
                    "The idempotency key was already used with a different payload",
                ));
            }
            let row = fetch_record(&state.db, &table, record_id, user.domain_id).await?;
            let record = record_from_row(row)?;
            let read_policy = load_policy(&state.db, &table, "read", None).await?;
            let read_field_policies =
                load_field_policies(&state.db, &table, "read", &fields).await?;
            return Ok((
                StatusCode::CREATED,
                Json(redact_record(
                    record,
                    &read_policy,
                    &read_field_policies,
                    &user,
                )),
            ));
        }
    }

    let mut tx = state.db.begin().await?;
    let record = insert_record(&mut tx, &table, user.domain_id, user.user_id, data).await?;
    audit_record(&mut tx, &table, &record, "insert", None).await?;
    if let Some(key) = idempotency_key.as_deref() {
        sqlx::query(
            "INSERT INTO sys_create_idempotency
             (domain_id, user_id, table_name, idempotency_key, request_hash, record_id)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(user.domain_id)
        .bind(user.user_id)
        .bind(&table)
        .bind(key)
        .bind(request_hash)
        .bind(record.sys_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            if let sqlx::Error::Database(database_error) = &error {
                if database_error.is_unique_violation() {
                    return ApiError::conflict("The idempotency key was already used");
                }
            }
            ApiError::from(error)
        })?;
    }
    tx.commit().await?;

    let read_policy = load_policy(&state.db, &table, "read", None).await?;
    let read_field_policies = load_field_policies(&state.db, &table, "read", &fields).await?;
    Ok((
        StatusCode::CREATED,
        Json(redact_record(
            record,
            &read_policy,
            &read_field_policies,
            &user,
        )),
    ))
}

fn validate_idempotency_key(key: &str) -> Result<(), ApiError> {
    if key.len() > 128
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(ApiError::bad_request(
            "Idempotency-Key must contain 1 to 128 ASCII letters, digits, '-' or '_'",
        ));
    }
    Ok(())
}

fn idempotency_insert_error(error: sqlx::Error) -> ApiError {
    if let sqlx::Error::Database(database_error) = &error {
        if database_error.is_unique_violation() {
            return ApiError::conflict("The idempotency key was already used");
        }
    }
    ApiError::from(error)
}

fn validate_lifecycle_state_transition(
    table: &str,
    old_data: &Value,
    new_data: &Value,
) -> Result<(), ApiError> {
    if !matches!(table, "task" | "incident" | "problem" | "change_request") {
        return Ok(());
    }
    let old_state = old_data.get("state").and_then(Value::as_str);
    let new_state = new_data.get("state").and_then(Value::as_str);
    let Some(new_state) = new_state else {
        return Ok(());
    };
    let Some(old_state) = old_state else {
        if new_state == "new" {
            return Ok(());
        }
        return Err(ApiError::conflict(format!(
            "A new lifecycle record must start in 'new'; received '{new_state}'"
        )));
    };
    if old_state == new_state {
        return Ok(());
    }
    let allowed = match old_state {
        "new" => matches!(new_state, "in_progress" | "on_hold" | "resolved" | "closed"),
        "in_progress" => matches!(new_state, "on_hold" | "resolved" | "closed"),
        "on_hold" => matches!(new_state, "in_progress" | "resolved" | "closed"),
        "resolved" => matches!(new_state, "in_progress" | "closed"),
        "closed" => false,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(ApiError::conflict(format!(
            "Invalid lifecycle state transition from '{old_state}' to '{new_state}'"
        )))
    }
}

async fn update_record(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path((table, record_id)): Path<(String, Uuid)>,
    headers: HeaderMap,
    Json(patch): Json<Value>,
) -> Result<Json<RecordView>, ApiError> {
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let supplied_fields = input_object_keys(&patch)?;
    if supplied_fields.is_empty() {
        return Err(ApiError::bad_request(
            "Update body must contain at least one field",
        ));
    }
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    if let Some(key) = idempotency_key.as_deref() {
        validate_idempotency_key(key)?;
    }
    let request_hash = serde_json::to_string(&patch)
        .map_err(|_| ApiError::bad_request("Update payload could not be encoded"))?;
    if let Some(key) = idempotency_key.as_deref() {
        let existing: Option<(String, i32, Option<SqlJson<RecordView>>)> = sqlx::query_as(
            "SELECT request_hash, result_status, result_record
             FROM sys_mutation_idempotency
             WHERE domain_id = $1 AND user_id = $2 AND table_name = $3
               AND record_id = $4 AND operation = 'update' AND idempotency_key = $5",
        )
        .bind(user.domain_id)
        .bind(user.user_id)
        .bind(&table)
        .bind(record_id)
        .bind(key)
        .fetch_optional(&state.db)
        .await?;
        if let Some((saved_hash, _status, result_record)) = existing {
            if saved_hash != request_hash {
                return Err(ApiError::conflict(
                    "The idempotency key was already used with a different payload",
                ));
            }
            if let Some(record) = result_record {
                return Ok(Json(record.0));
            }
        }
    }
    let mut tx = state.db.begin().await?;
    let old_row = sqlx::query(
        "SELECT sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                sys_updated_by, sys_mod_count
         FROM sys_record
         WHERE sys_id = $1 AND table_name = $2 AND domain_id = $3
         ",
    )
    .bind(record_id)
    .bind(&table)
    .bind(user.domain_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let old_record = record_from_row(old_row)?;
    let mut data = old_record.data.clone();
    for (key, value) in patch
        .as_object()
        .ok_or_else(|| ApiError::bad_request("Record body must be a JSON object"))?
    {
        data[key] = value.clone();
    }
    validate_lifecycle_state_transition(&table, &old_record.data, &data)?;

    let table_policy = load_policy(&state.db, &table, "update", None).await?;
    ensure_access(&table_policy, &user, &data)?;
    check_write_fields(
        &state,
        &table,
        "update",
        &supplied_fields,
        &fields,
        &table_policy,
        &user,
        &data,
    )
    .await?;
    validate_record(&state.db, &data, &fields, user.domain_id).await?;

    let updated = sqlx::query(
        "UPDATE sys_record
         SET data = $1, sys_updated_on = CURRENT_TIMESTAMP, sys_updated_by = $2,
             sys_mod_count = sys_mod_count + 1
         WHERE sys_id = $3
         RETURNING sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                   sys_updated_by, sys_mod_count",
    )
    .bind(SqlJson(data))
    .bind(user.user_id)
    .bind(record_id)
    .fetch_one(&mut *tx)
    .await?;
    let record = record_from_row(updated)?;
    append_record_change(
        &mut tx,
        user.domain_id,
        &table,
        record.sys_id,
        Some(user.user_id),
        RecordOperation::Update,
        Some(old_record.sys_mod_count),
        record.sys_mod_count,
        Some(&record.data),
    )
    .await?;
    audit_record(&mut tx, &table, &record, "update", Some(old_record.data)).await?;
    if let Some(key) = idempotency_key.as_deref() {
        sqlx::query(
            "INSERT INTO sys_mutation_idempotency
             (domain_id, user_id, table_name, record_id, operation, idempotency_key,
              request_hash, result_status, result_record)
             VALUES ($1, $2, $3, $4, 'update', $5, $6, 200, $7)",
        )
        .bind(user.domain_id)
        .bind(user.user_id)
        .bind(&table)
        .bind(record_id)
        .bind(key)
        .bind(request_hash)
        .bind(SqlJson(record.clone()))
        .execute(&mut *tx)
        .await
        .map_err(idempotency_insert_error)?;
    }
    tx.commit().await?;

    let read_policy = load_policy(&state.db, &table, "read", None).await?;
    let read_field_policies = load_field_policies(&state.db, &table, "read", &fields).await?;
    Ok(Json(redact_record(
        record,
        &read_policy,
        &read_field_policies,
        &user,
    )))
}

async fn delete_record(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path((table, record_id)): Path<(String, Uuid)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    get_table_row(&state.db, &table).await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    if let Some(key) = idempotency_key.as_deref() {
        validate_idempotency_key(key)?;
        let existing: Option<(String, i32)> = sqlx::query_as(
            "SELECT request_hash, result_status
             FROM sys_mutation_idempotency
             WHERE domain_id = $1 AND user_id = $2 AND table_name = $3
               AND record_id = $4 AND operation = 'delete' AND idempotency_key = $5",
        )
        .bind(user.domain_id)
        .bind(user.user_id)
        .bind(&table)
        .bind(record_id)
        .bind(key)
        .fetch_optional(&state.db)
        .await?;
        if existing.is_some() {
            return Ok(StatusCode::NO_CONTENT);
        }
    }
    let mut tx = state.db.begin().await?;
    let row = sqlx::query(
        "SELECT sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                sys_updated_by, sys_mod_count
         FROM sys_record
         WHERE sys_id = $1 AND table_name = $2 AND domain_id = $3
         ",
    )
    .bind(record_id)
    .bind(&table)
    .bind(user.domain_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let record = record_from_row(row)?;
    let policy = load_policy(&state.db, &table, "delete", None).await?;
    ensure_access(&policy, &user, &record.data)?;
    audit_record(
        &mut tx,
        &table,
        &record,
        "delete",
        Some(record.data.clone()),
    )
    .await?;
    let deleted_revision = record
        .sys_mod_count
        .checked_add(1)
        .ok_or_else(ApiError::internal)?;
    append_record_change(
        &mut tx,
        user.domain_id,
        &table,
        record.sys_id,
        Some(user.user_id),
        RecordOperation::Delete,
        Some(record.sys_mod_count),
        deleted_revision,
        None,
    )
    .await?;
    sqlx::query("DELETE FROM sys_record WHERE sys_id = $1")
        .bind(record_id)
        .execute(&mut *tx)
        .await?;
    if let Some(key) = idempotency_key.as_deref() {
        sqlx::query(
            "INSERT INTO sys_mutation_idempotency
             (domain_id, user_id, table_name, record_id, operation, idempotency_key,
              request_hash, result_status, result_record)
             VALUES ($1, $2, $3, $4, 'delete', $5, 'delete', 204, NULL)",
        )
        .bind(user.domain_id)
        .bind(user.user_id)
        .bind(&table)
        .bind(record_id)
        .bind(key)
        .execute(&mut *tx)
        .await
        .map_err(idempotency_insert_error)?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn import_csv(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Path(table): Path<String>,
    csv_bytes: Bytes,
) -> Result<Json<ImportResult>, ApiError> {
    if csv_bytes.is_empty() || csv_bytes.len() > MAX_CSV_BYTES {
        return Err(ApiError::bad_request(
            "CSV must be non-empty and no larger than 1 MiB",
        ));
    }
    get_table_row(&state.db, &table).await?;
    let fields = get_field_defs(&state.db, &table).await?;
    let mut reader = csv::ReaderBuilder::new()
        .flexible(false)
        .from_reader(csv_bytes.as_ref());
    let headers = reader
        .headers()
        .map_err(|error| ApiError::bad_request(format!("Invalid CSV header row: {error}")))?;
    let headers = headers
        .iter()
        .enumerate()
        .map(|(index, name)| {
            if index == 0 {
                name.trim_start_matches('\u{feff}').to_owned()
            } else {
                name.to_owned()
            }
        })
        .collect::<Vec<_>>();
    if headers.is_empty() || headers.iter().any(String::is_empty) {
        return Err(ApiError::bad_request(
            "CSV must have non-empty column names in its first row",
        ));
    }
    if headers.iter().collect::<HashSet<_>>().len() != headers.len() {
        return Err(ApiError::bad_request("CSV contains duplicate column names"));
    }

    let mut parsed_records = Vec::new();
    for (index, row_result) in reader.records().enumerate() {
        let row_number = index + 2;
        if parsed_records.len() >= MAX_CSV_ROWS {
            return Err(ApiError::bad_request(format!(
                "CSV is limited to {MAX_CSV_ROWS} data rows"
            )));
        }
        let row = row_result.map_err(|error| {
            ApiError::bad_request(format!("Invalid CSV row {row_number}: {error}"))
        })?;
        let mut data = serde_json::Map::new();
        let mut supplied_fields = HashSet::new();
        for (column, raw_value) in headers.iter().zip(row.iter()) {
            let Some(field) = fields.get(column) else {
                return Err(ApiError::bad_request(format!(
                    "CSV row {row_number} contains unknown field '{column}'"
                )));
            };
            if field.read_only {
                return Err(ApiError::bad_request(format!(
                    "CSV field '{column}' is read-only"
                )));
            }
            supplied_fields.insert(column.clone());
            data.insert(
                column.clone(),
                parse_csv_value(field, raw_value).map_err(|error| {
                    ApiError::bad_request(format!(
                        "Invalid value for '{column}' on CSV row {row_number}: {}",
                        error.message
                    ))
                })?,
            );
        }
        let mut value = Value::Object(data);
        apply_defaults(&mut value, &fields)?;
        parsed_records.push((value, supplied_fields, row_number));
    }
    if parsed_records.is_empty() {
        return Err(ApiError::bad_request(
            "CSV must contain at least one data row",
        ));
    }

    let table_policy = load_policy(&state.db, &table, "create", None).await?;
    for (data, supplied_fields, row_number) in &parsed_records {
        ensure_access(&table_policy, &user, data).map_err(|_| {
            ApiError::forbidden_with_message(format!(
                "Import is not allowed for CSV row {row_number}"
            ))
        })?;
        check_write_fields(
            &state,
            &table,
            "create",
            supplied_fields,
            &fields,
            &table_policy,
            &user,
            data,
        )
        .await?;
        validate_record(&state.db, data, &fields, user.domain_id)
            .await
            .map_err(|error| {
                ApiError::bad_request(format!(
                    "Invalid record on CSV row {row_number}: {}",
                    error.message
                ))
            })?;
    }

    let mut tx = state.db.begin().await?;
    let mut ids = Vec::with_capacity(parsed_records.len());
    for (data, _, _) in parsed_records {
        let record = insert_record(&mut tx, &table, user.domain_id, user.user_id, data).await?;
        audit_record(&mut tx, &table, &record, "insert", None).await?;
        ids.push(record.sys_id);
    }
    tx.commit().await?;
    Ok(Json(ImportResult {
        imported: ids.len(),
        sys_ids: ids,
    }))
}

async fn get_table_row(db: &SqlitePool, table: &str) -> Result<SqliteRow, ApiError> {
    sqlx::query(
        "SELECT name, label, plural_label, description
         FROM sys_table WHERE name = $1 AND is_active = TRUE",
    )
    .bind(table)
    .fetch_optional(db)
    .await?
    .ok_or_else(ApiError::not_found)
}

pub(crate) async fn get_field_defs(
    db: &SqlitePool,
    table: &str,
) -> Result<BTreeMap<String, FieldDef>, ApiError> {
    let rows = sqlx::query(
        "WITH RECURSIVE hierarchy AS (
             SELECT name, parent_table, 0 AS depth
             FROM sys_table WHERE name = $1 AND is_active = TRUE
             UNION ALL
             SELECT parent.name, parent.parent_table, hierarchy.depth + 1
             FROM sys_table parent
             JOIN hierarchy ON parent.name = hierarchy.parent_table
         )
         SELECT f.sys_id, f.name, f.label, f.field_type,
                f.max_length, f.mandatory, f.read_only, f.default_value,
                f.reference_table
         FROM hierarchy
         JOIN sys_field f ON f.table_name = hierarchy.name
         WHERE f.is_active = TRUE
         ORDER BY hierarchy.depth DESC, f.ordinal",
    )
    .bind(table)
    .fetch_all(db)
    .await?;

    let mut fields = BTreeMap::new();
    for row in rows {
        let default_value: Option<SqlJson<Value>> = row.try_get("default_value")?;
        let field = FieldDef {
            sys_id: row.try_get("sys_id")?,
            name: row.try_get("name")?,
            label: row.try_get("label")?,
            field_type: row.try_get("field_type")?,
            max_length: row.try_get("max_length")?,
            mandatory: row.try_get("mandatory")?,
            read_only: row.try_get("read_only")?,
            default_value: default_value.map(|json| json.0),
            reference_table: row.try_get("reference_table")?,
        };
        fields.insert(field.name.clone(), field);
    }
    Ok(fields)
}

pub(crate) async fn load_field_policies(
    db: &SqlitePool,
    table: &str,
    operation: &str,
    fields: &BTreeMap<String, FieldDef>,
) -> Result<HashMap<String, AccessPolicy>, ApiError> {
    let mut policies = HashMap::new();
    for field in fields.keys() {
        let policy = load_policy(db, table, operation, Some(field)).await?;
        if !policy.is_empty() {
            policies.insert(field.clone(), policy);
        }
    }
    Ok(policies)
}

async fn check_write_fields(
    state: &AppState,
    table: &str,
    operation: &str,
    supplied_fields: &HashSet<String>,
    fields: &BTreeMap<String, FieldDef>,
    table_policy: &AccessPolicy,
    user: &AuthUser,
    record: &Value,
) -> Result<(), ApiError> {
    for name in supplied_fields {
        let field = fields
            .get(name)
            .ok_or_else(|| ApiError::bad_request(format!("Unknown field '{name}'")))?;
        if field.read_only {
            return Err(ApiError::bad_request(format!(
                "Field '{name}' is read-only"
            )));
        }
        let policy = load_policy(&state.db, table, operation, Some(name)).await?;
        if !field_write_allowed(table_policy, Some(&policy), user, record) {
            return Err(ApiError::forbidden());
        }
    }
    Ok(())
}

fn input_object_keys(value: &Value) -> Result<HashSet<String>, ApiError> {
    value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .ok_or_else(|| ApiError::bad_request("Record body must be a JSON object"))
}

fn apply_defaults(record: &mut Value, fields: &BTreeMap<String, FieldDef>) -> Result<(), ApiError> {
    let object = record
        .as_object_mut()
        .ok_or_else(|| ApiError::bad_request("Record body must be a JSON object"))?;
    for field in fields.values() {
        if !object.contains_key(&field.name) {
            if let Some(default_value) = &field.default_value {
                object.insert(field.name.clone(), default_value.clone());
            }
        }
    }
    Ok(())
}

async fn validate_record(
    db: &SqlitePool,
    record: &Value,
    fields: &BTreeMap<String, FieldDef>,
    domain_id: Uuid,
) -> Result<(), ApiError> {
    let object = record
        .as_object()
        .ok_or_else(|| ApiError::bad_request("Record body must be a JSON object"))?;
    for key in object.keys() {
        if !fields.contains_key(key) {
            return Err(ApiError::bad_request(format!("Unknown field '{key}'")));
        }
    }
    for field in fields.values() {
        let value = object.get(&field.name);
        if field.mandatory
            && value.is_none_or(|value| {
                value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty())
            })
        {
            return Err(ApiError::bad_request(format!(
                "Field '{}' is required",
                field.name
            )));
        }
        let Some(value) = value.filter(|value| !value.is_null()) else {
            continue;
        };
        validate_field_value(db, field, value, domain_id).await?;
    }
    Ok(())
}

async fn validate_field_value(
    db: &SqlitePool,
    field: &FieldDef,
    value: &Value,
    domain_id: Uuid,
) -> Result<(), ApiError> {
    let valid = match field.field_type.as_str() {
        "string" | "journal" => {
            let Some(text) = value.as_str() else {
                return Err(type_error(&field.name, "a string"));
            };
            if field
                .max_length
                .is_some_and(|max_length| text.chars().count() > max_length as usize)
            {
                return Err(ApiError::bad_request(format!(
                    "Field '{}' exceeds its maximum length",
                    field.name
                )));
            }
            true
        }
        "integer" => value.as_i64().is_some(),
        "decimal" => value.as_f64().is_some(),
        "boolean" => value.is_boolean(),
        "uuid" => value
            .as_str()
            .and_then(|text| Uuid::parse_str(text).ok())
            .is_some(),
        "reference" => {
            let Some(record_id) = value.as_str().and_then(|text| Uuid::parse_str(text).ok()) else {
                return Err(type_error(&field.name, "a record UUID"));
            };
            let referenced_table = field.reference_table.as_deref().ok_or_else(|| {
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Reference field metadata is invalid",
                )
            })?;
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM sys_record
                 WHERE sys_id = $1 AND table_name = $2 AND domain_id = $3)",
            )
            .bind(record_id)
            .bind(referenced_table)
            .bind(domain_id)
            .fetch_one(db)
            .await?;
            if !exists {
                return Err(ApiError::bad_request(format!(
                    "Field '{}' references a record that does not exist in this domain",
                    field.name
                )));
            }
            true
        }
        "choice" => {
            let Some(choice) = value.as_str() else {
                return Err(type_error(&field.name, "a choice value"));
            };
            sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1 FROM sys_choice
                    WHERE field_id = $1 AND value = $2 AND active = TRUE
                 )",
            )
            .bind(field.sys_id)
            .bind(choice)
            .fetch_one(db)
            .await?
        }
        "datetime" => value
            .as_str()
            .is_some_and(|text| DateTime::parse_from_rfc3339(text).is_ok()),
        "date" => value
            .as_str()
            .is_some_and(|text| NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok()),
        "json" => true,
        other => {
            tracing::error!(field_type = other, field = %field.name, "unsupported metadata field type");
            return Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Field metadata contains an unsupported type",
            ));
        }
    };
    if valid {
        Ok(())
    } else {
        Err(type_error(&field.name, expected_type(&field.field_type)))
    }
}

fn expected_type(field_type: &str) -> &'static str {
    match field_type {
        "integer" => "an integer",
        "decimal" => "a number",
        "boolean" => "a boolean",
        "uuid" => "a UUID",
        "choice" => "an active choice value",
        "datetime" => "an RFC 3339 datetime",
        "date" => "a YYYY-MM-DD date",
        _ => "a valid value",
    }
}

fn type_error(field: &str, expected: &str) -> ApiError {
    ApiError::bad_request(format!("Field '{field}' must be {expected}"))
}

fn parse_csv_value(field: &FieldDef, value: &str) -> Result<Value, ApiError> {
    if value.is_empty() {
        return Ok(Value::Null);
    }
    match field.field_type.as_str() {
        "integer" => value
            .trim()
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| type_error(&field.name, "an integer")),
        "decimal" => value
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| type_error(&field.name, "a finite number")),
        "boolean" => match value.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Ok(Value::Bool(true)),
            "false" | "0" => Ok(Value::Bool(false)),
            _ => Err(type_error(&field.name, "true, false, 1, or 0")),
        },
        "json" => serde_json::from_str(value).map_err(|_| type_error(&field.name, "valid JSON")),
        _ => Ok(Value::String(value.to_owned())),
    }
}

async fn insert_record(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: &str,
    domain_id: Uuid,
    actor_id: Uuid,
    data: Value,
) -> Result<RecordView, ApiError> {
    let row = sqlx::query(
        "INSERT INTO sys_record
         (table_name, domain_id, data, sys_created_by, sys_updated_by)
         VALUES ($1, $2, $3, $4, $4)
         RETURNING sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                   sys_updated_by, sys_mod_count",
    )
    .bind(table)
    .bind(domain_id)
    .bind(SqlJson(data))
    .bind(actor_id)
    .fetch_one(&mut **tx)
    .await?;
    let record = record_from_row(row)?;
    append_record_change(
        tx,
        domain_id,
        table,
        record.sys_id,
        Some(actor_id),
        RecordOperation::Create,
        None,
        record.sys_mod_count,
        Some(&record.data),
    )
    .await?;
    Ok(record)
}

async fn audit_record(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    table: &str,
    record: &RecordView,
    operation: &str,
    before_data: Option<Value>,
) -> Result<(), ApiError> {
    let after_data = if operation == "delete" {
        None
    } else {
        Some(SqlJson(record.data.clone()))
    };
    sqlx::query(
        "INSERT INTO sys_audit
         (record_id, table_name, operation, actor_id, before_data, after_data)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(record.sys_id)
    .bind(table)
    .bind(operation)
    .bind(record.sys_updated_by)
    .bind(before_data.map(SqlJson))
    .bind(after_data)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn fetch_record(
    db: &SqlitePool,
    table: &str,
    record_id: Uuid,
    domain_id: Uuid,
) -> Result<SqliteRow, ApiError> {
    sqlx::query(
        "SELECT sys_id, data, sys_created_on, sys_created_by, sys_updated_on,
                sys_updated_by, sys_mod_count
         FROM sys_record
         WHERE sys_id = $1 AND table_name = $2 AND domain_id = $3",
    )
    .bind(record_id)
    .bind(table)
    .bind(domain_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(ApiError::not_found)
}

fn record_from_row(row: SqliteRow) -> Result<RecordView, ApiError> {
    let SqlJson(data) = row.try_get::<SqlJson<Value>, _>("data")?;
    Ok(RecordView {
        sys_id: row.try_get("sys_id")?,
        data,
        sys_created_on: row.try_get("sys_created_on")?,
        sys_created_by: row.try_get("sys_created_by")?,
        sys_updated_on: row.try_get("sys_updated_on")?,
        sys_updated_by: row.try_get("sys_updated_by")?,
        sys_mod_count: row.try_get("sys_mod_count")?,
    })
}

fn redact_record(
    mut record: RecordView,
    table_policy: &AccessPolicy,
    field_policies: &HashMap<String, AccessPolicy>,
    user: &AuthUser,
) -> RecordView {
    record.data = filter_readable_fields(&record.data, table_policy, field_policies, user);
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{
        SqlitePool,
        sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    };
    use std::str::FromStr;

    fn field(name: &str, field_type: &str) -> FieldDef {
        FieldDef {
            sys_id: Uuid::new_v4(),
            name: name.to_owned(),
            label: name.to_owned(),
            field_type: field_type.to_owned(),
            max_length: None,
            mandatory: false,
            read_only: false,
            default_value: None,
            reference_table: None,
        }
    }

    #[test]
    fn lifecycle_state_transitions_reject_closed_and_illegal_moves() {
        let old = serde_json::json!({"state": "new"});
        let in_progress = serde_json::json!({"state": "in_progress"});
        assert!(validate_lifecycle_state_transition("incident", &old, &in_progress).is_ok());
        assert!(
            validate_lifecycle_state_transition(
                "incident",
                &serde_json::json!({"state": "closed"}),
                &in_progress,
            )
            .is_err()
        );
        assert!(
            validate_lifecycle_state_transition(
                "change_request",
                &serde_json::json!({"state": "resolved"}),
                &serde_json::json!({"state": "on_hold"}),
            )
            .is_err()
        );
    }

    #[test]
    fn csv_values_are_typed_and_invalid_values_rejected() {
        let priority = field("priority", "integer");
        let active = field("active", "boolean");
        let payload = field("payload", "json");

        assert_eq!(parse_csv_value(&priority, "4").unwrap(), Value::from(4));
        assert_eq!(
            parse_csv_value(&active, "false").unwrap(),
            Value::Bool(false)
        );
        assert_eq!(
            parse_csv_value(&payload, r#"{"enabled":true}"#).unwrap(),
            serde_json::json!({"enabled": true})
        );
        assert!(parse_csv_value(&priority, "four").is_err());
        assert!(parse_csv_value(&active, "yes").is_err());
    }

    #[test]
    fn csv_empty_cells_become_null_for_mandatory_validation() {
        assert_eq!(
            parse_csv_value(&field("name", "string"), "").unwrap(),
            Value::Null
        );
    }

    #[tokio::test]
    async fn sqlite_record_json_uuid_timestamps_and_audit_round_trip() {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true)
            .shared_cache(true);
        let db: SqlitePool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        assert!(crate::auth::needs_admin_setup(&db).await.unwrap());
        crate::auth::create_initial_admin(
            &db,
            "testadmin".to_owned(),
            "a-long-test-password".to_owned(),
        )
        .await
        .unwrap();
        assert!(!crate::auth::needs_admin_setup(&db).await.unwrap());
        assert!(
            crate::auth::create_initial_admin(
                &db,
                "secondadmin".to_owned(),
                "another-long-password".to_owned(),
            )
            .await
            .is_err()
        );

        let domain_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        let actor_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_user WHERE username = 'testadmin'")
                .fetch_one(&db)
                .await
                .unwrap();
        let admin_role_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_role WHERE name = 'platform_admin'")
                .fetch_one(&db)
                .await
                .unwrap();
        let user = AuthUser {
            user_id: actor_id,
            domain_id,
            display_name: "Test Admin".to_owned(),
            role_ids: HashSet::from([admin_role_id]),
            role_names: HashSet::from(["platform_admin".to_owned()]),
            group_ids: HashSet::new(),
        };
        let state = crate::state::AppState::new(
            db.clone(),
            "test-jwt-secret-with-at-least-32-bytes".to_owned(),
        );
        let mut idempotency_headers = axum::http::HeaderMap::new();
        idempotency_headers.insert(
            "idempotency-key",
            axum::http::HeaderValue::from_static("create-test-key"),
        );
        let payload = serde_json::json!({"name": "idempotent-api-node", "ci_class": "server"});
        let (first_status, first) = create_record(
            State(state.clone()),
            axum::Extension(user.clone()),
            Path("cmdb_ci".to_owned()),
            idempotency_headers.clone(),
            Json(payload.clone()),
        )
        .await
        .unwrap();
        let (second_status, second) = create_record(
            State(state.clone()),
            axum::Extension(user.clone()),
            Path("cmdb_ci".to_owned()),
            idempotency_headers.clone(),
            Json(payload),
        )
        .await
        .unwrap();
        assert_eq!(first_status, StatusCode::CREATED);
        assert_eq!(second_status, StatusCode::CREATED);
        assert_eq!(first.sys_id, second.sys_id);

        let mismatch = create_record(
            State(state),
            axum::Extension(user.clone()),
            Path("cmdb_ci".to_owned()),
            idempotency_headers,
            Json(serde_json::json!({"name": "different-payload", "ci_class": "server"})),
        )
        .await;
        assert!(matches!(
            mismatch,
            Err(error) if error.status == StatusCode::CONFLICT
        ));

        let data = serde_json::json!({"name": "api-node", "ci_class": "server"});
        let mut tx = db.begin().await.unwrap();
        let record = insert_record(&mut tx, "cmdb_ci", domain_id, actor_id, data.clone())
            .await
            .unwrap();
        audit_record(&mut tx, "cmdb_ci", &record, "insert", None)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut update_headers = axum::http::HeaderMap::new();
        update_headers.insert(
            "idempotency-key",
            axum::http::HeaderValue::from_static("update-test-key"),
        );
        let updated = update_record(
            State(crate::state::AppState::new(
                db.clone(),
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            )),
            axum::Extension(user.clone()),
            Path(("cmdb_ci".to_owned(), record.sys_id)),
            update_headers.clone(),
            Json(serde_json::json!({"name": "api-node-updated"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(updated.sys_mod_count, 1);
        assert_eq!(updated.data["name"], "api-node-updated");

        let replayed_update = update_record(
            State(crate::state::AppState::new(
                db.clone(),
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            )),
            axum::Extension(user.clone()),
            Path(("cmdb_ci".to_owned(), record.sys_id)),
            update_headers.clone(),
            Json(serde_json::json!({"name": "api-node-updated"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(replayed_update.sys_mod_count, 1);

        let mut delete_headers = axum::http::HeaderMap::new();
        delete_headers.insert(
            "idempotency-key",
            axum::http::HeaderValue::from_static("delete-test-key"),
        );
        let delete_status = delete_record(
            State(crate::state::AppState::new(
                db.clone(),
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            )),
            axum::Extension(user.clone()),
            Path(("cmdb_ci".to_owned(), record.sys_id)),
            delete_headers.clone(),
        )
        .await
        .unwrap();
        assert_eq!(delete_status, StatusCode::NO_CONTENT);
        let replayed_delete = delete_record(
            State(crate::state::AppState::new(
                db.clone(),
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            )),
            axum::Extension(user),
            Path(("cmdb_ci".to_owned(), record.sys_id)),
            delete_headers,
        )
        .await
        .unwrap();
        assert_eq!(replayed_delete, StatusCode::NO_CONTENT);
        let remaining_records: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM sys_record WHERE sys_id = $1")
                .bind(record.sys_id)
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(remaining_records, 0);

        let changes = sqlx::query(
            "SELECT operation, base_revision, revision, record_data
             FROM sys_sync_event WHERE record_id = $1 ORDER BY sequence",
        )
        .bind(record.sys_id)
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(
            changes[0].try_get::<String, _>("operation").unwrap(),
            "create"
        );
        assert_eq!(
            changes[1].try_get::<String, _>("operation").unwrap(),
            "update"
        );
        assert_eq!(
            changes[2].try_get::<String, _>("operation").unwrap(),
            "delete"
        );
        assert_eq!(
            changes[1]
                .try_get::<Option<i32>, _>("base_revision")
                .unwrap(),
            Some(0)
        );
        assert_eq!(changes[1].try_get::<i32, _>("revision").unwrap(), 1);
        assert_eq!(
            changes[2]
                .try_get::<Option<i32>, _>("base_revision")
                .unwrap(),
            Some(1)
        );
        assert_eq!(changes[2].try_get::<i32, _>("revision").unwrap(), 2);
        let deleted_data: Option<SqlJson<Value>> = changes[2].try_get("record_data").unwrap();
        assert!(deleted_data.is_none());

        assert!(
            fetch_record(&db, "cmdb_ci", record.sys_id, domain_id)
                .await
                .is_err()
        );

        let row = sqlx::query(
            "SELECT operation, actor_id, before_data, after_data
             FROM sys_audit WHERE record_id = $1 AND operation = 'insert'",
        )
        .bind(record.sys_id)
        .fetch_one(&db)
        .await
        .unwrap();
        let after_data: SqlJson<Value> = row.try_get("after_data").unwrap();
        let before_data: Option<SqlJson<Value>> = row.try_get("before_data").unwrap();
        assert_eq!(row.try_get::<String, _>("operation").unwrap(), "insert");
        assert_eq!(row.try_get::<Uuid, _>("actor_id").unwrap(), actor_id);
        assert_eq!(after_data.0, data);
        assert!(before_data.is_none());
    }

    #[tokio::test]
    async fn archived_fields_are_hidden_while_record_values_are_preserved() {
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
        let domain_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        let record_data = serde_json::json!({"short_description": "preserved"});
        sqlx::query(
            "INSERT INTO sys_record (table_name, domain_id, data)
             VALUES ('task', $1, $2)",
        )
        .bind(domain_id)
        .bind(SqlJson(record_data.clone()))
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE sys_field SET is_active = FALSE
             WHERE table_name = 'task' AND name = 'short_description'",
        )
        .execute(&db)
        .await
        .unwrap();

        let fields = get_field_defs(&db, "task").await.unwrap();
        assert!(!fields.contains_key("short_description"));
        let stored_data: SqlJson<Value> =
            sqlx::query_scalar("SELECT data FROM sys_record WHERE table_name = 'task'")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(stored_data.0, record_data);
    }

    #[tokio::test]
    async fn record_pages_return_100_records_and_a_cursor_until_exhausted() {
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
        let domain_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        for index in 0..201 {
            sqlx::query(
                "INSERT INTO sys_record (table_name, domain_id, data)
                 VALUES ($1, $2, $3)",
            )
            .bind("task")
            .bind(domain_id)
            .bind(SqlJson(
                serde_json::json!({"number": format!("TASK-{index}")}),
            ))
            .execute(&db)
            .await
            .unwrap();
        }
        let user = AuthUser {
            user_id: Uuid::new_v4(),
            domain_id,
            display_name: "Test admin".to_owned(),
            role_ids: HashSet::new(),
            role_names: HashSet::from(["platform_admin".to_owned()]),
            group_ids: HashSet::new(),
        };
        let policy = load_policy(&db, "task", "read", None).await.unwrap();
        let fields = get_field_defs(&db, "task").await.unwrap();

        let first = fetch_record_page(
            &db,
            &user,
            "task",
            ListQuery {
                limit: Some(100),
                offset: Some(0),
                sort_by: None,
                sort_direction: None,
            },
            &policy,
            &fields,
        )
        .await
        .unwrap();
        assert_eq!(first.records.len(), 100);
        let second_offset = first.next_offset.unwrap();
        let second = fetch_record_page(
            &db,
            &user,
            "task",
            ListQuery {
                limit: Some(100),
                offset: Some(second_offset),
                sort_by: None,
                sort_direction: None,
            },
            &policy,
            &fields,
        )
        .await
        .unwrap();
        assert_eq!(second.records.len(), 100);
        let third_offset = second.next_offset.unwrap();
        let third = fetch_record_page(
            &db,
            &user,
            "task",
            ListQuery {
                limit: Some(100),
                offset: Some(third_offset),
                sort_by: None,
                sort_direction: None,
            },
            &policy,
            &fields,
        )
        .await
        .unwrap();
        assert_eq!(third.records.len(), 1);
        assert_eq!(third.next_offset, None);

        let unique_ids = first
            .records
            .iter()
            .chain(&second.records)
            .chain(&third.records)
            .map(|record| record.sys_id)
            .collect::<HashSet<_>>();
        assert_eq!(unique_ids.len(), 201);

        let sorted = fetch_record_page(
            &db,
            &user,
            "task",
            ListQuery {
                limit: Some(3),
                offset: Some(0),
                sort_by: Some("number".to_owned()),
                sort_direction: Some("asc".to_owned()),
            },
            &policy,
            &fields,
        )
        .await
        .unwrap();
        let values = sorted
            .records
            .iter()
            .map(|record| record.data["number"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(values, ["TASK-0", "TASK-1", "TASK-10"]);
        assert!(sorted.next_offset.is_some());

        let descending = fetch_record_page(
            &db,
            &user,
            "task",
            ListQuery {
                limit: Some(1),
                offset: Some(0),
                sort_by: Some("number".to_owned()),
                sort_direction: Some("desc".to_owned()),
            },
            &policy,
            &fields,
        )
        .await
        .unwrap();
        assert_eq!(
            descending.records[0].data["number"].as_str(),
            Some("TASK-99")
        );

        let invalid_sort = fetch_record_page(
            &db,
            &user,
            "task",
            ListQuery {
                limit: Some(1),
                offset: Some(0),
                sort_by: Some("not_a_field".to_owned()),
                sort_direction: Some("asc".to_owned()),
            },
            &policy,
            &fields,
        )
        .await;
        assert!(invalid_sort.is_err());

        let reader_role: Uuid = sqlx::query_scalar(
            "INSERT INTO sys_role (name) VALUES ('sort_reader') RETURNING sys_id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        let condition = SqlJson(Value::Object(serde_json::Map::new()));
        for (field_name, effect) in [(None, "allow"), (Some("number"), "deny")] {
            sqlx::query(
                "INSERT INTO sys_acl (table_name, field_name, operation, role_id, effect, condition)
                 VALUES ('task', $1, 'read', $2, $3, $4)",
            )
            .bind(field_name)
            .bind(reader_role)
            .bind(effect)
            .bind(&condition)
            .execute(&db)
            .await
            .unwrap();
        }
        let reader = AuthUser {
            user_id: Uuid::new_v4(),
            domain_id,
            display_name: "Field-restricted reader".to_owned(),
            role_ids: HashSet::from([reader_role]),
            role_names: HashSet::from(["sort_reader".to_owned()]),
            group_ids: HashSet::new(),
        };
        let reader_policy = load_policy(&db, "task", "read", None).await.unwrap();
        let unreadable_sort = fetch_record_page(
            &db,
            &reader,
            "task",
            ListQuery {
                limit: Some(1),
                offset: Some(0),
                sort_by: Some("number".to_owned()),
                sort_direction: Some("asc".to_owned()),
            },
            &reader_policy,
            &fields,
        )
        .await;
        assert!(unreadable_sort.is_err());
    }
}
