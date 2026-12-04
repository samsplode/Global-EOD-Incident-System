//! Internal change log for synchronization. Stored record snapshots are unredacted;
//! do not expose this table without applying the same ACLs as record reads.

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Row, Sqlite, Transaction, types::Json as SqlJson};
use uuid::Uuid;

use crate::{
    acl::{filter_readable_fields, is_platform_admin, load_policy},
    api_error::ApiError,
    auth::AuthUser,
    records::{get_field_defs, load_field_policies},
    state::AppState,
};

#[derive(Clone, Copy)]
pub(crate) enum RecordOperation {
    Create,
    Update,
    Delete,
}

impl RecordOperation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

pub(crate) async fn append_record_change(
    tx: &mut Transaction<'_, Sqlite>,
    domain_id: Uuid,
    table_name: &str,
    record_id: Uuid,
    actor_id: Option<Uuid>,
    operation: RecordOperation,
    base_revision: Option<i32>,
    revision: i32,
    record_data: Option<&Value>,
) -> Result<(), sqlx::Error> {
    let (source_instance_id, protocol_version): (Uuid, i32) = sqlx::query_as(
        "SELECT instance_id, protocol_version FROM sys_sync_state WHERE singleton = 1",
    )
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO sys_sync_event
         (event_id, source_instance_id, protocol_version, domain_id, table_name,
          record_id, operation, base_revision, revision, actor_id, record_data)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(Uuid::new_v4())
    .bind(source_instance_id)
    .bind(protocol_version)
    .bind(domain_id)
    .bind(table_name)
    .bind(record_id)
    .bind(operation.as_str())
    .bind(base_revision)
    .bind(revision)
    .bind(actor_id)
    .bind(record_data.map(|data| SqlJson(data.clone())))
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[derive(Deserialize)]
struct PullQuery {
    cursor: Option<i64>,
    limit: Option<u32>,
    table: Option<String>,
}

#[derive(Serialize)]
struct SyncEventView {
    sequence: i64,
    event_id: Uuid,
    source_instance_id: Uuid,
    protocol_version: i32,
    table_name: String,
    record_id: Uuid,
    operation: String,
    base_revision: Option<i32>,
    revision: i32,
    actor_id: Option<Uuid>,
    record_data: Option<Value>,
    created_on: String,
}

#[derive(Serialize)]
struct SyncPullResponse {
    cursor: i64,
    next_cursor: i64,
    has_more: bool,
    events: Vec<SyncEventView>,
}

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/sync/pull", get(pull_events))
}

async fn pull_events(
    State(state): State<AppState>,
    axum::Extension(user): axum::Extension<AuthUser>,
    Query(query): Query<PullQuery>,
) -> Result<Json<SyncPullResponse>, ApiError> {
    let cursor = query.cursor.unwrap_or(0).max(0);
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as i64;
    let rows = if let Some(table) = query.table.as_deref() {
        sqlx::query(
            "SELECT sequence, event_id, source_instance_id, protocol_version,
                    table_name, record_id, operation, base_revision, revision,
                    actor_id, record_data, created_on
             FROM sys_sync_event
             WHERE domain_id = $1 AND sequence > $2 AND table_name = $3
             ORDER BY sequence ASC LIMIT $4",
        )
        .bind(user.domain_id)
        .bind(cursor)
        .bind(table)
        .bind(limit + 1)
        .fetch_all(&state.db)
        .await?
    } else {
        sqlx::query(
            "SELECT sequence, event_id, source_instance_id, protocol_version,
                    table_name, record_id, operation, base_revision, revision,
                    actor_id, record_data, created_on
             FROM sys_sync_event
             WHERE domain_id = $1 AND sequence > $2
             ORDER BY sequence ASC LIMIT $3",
        )
        .bind(user.domain_id)
        .bind(cursor)
        .bind(limit + 1)
        .fetch_all(&state.db)
        .await?
    };

    let has_more = rows.len() as i64 > limit;
    let mut next_cursor = cursor;
    let mut events = Vec::new();
    for row in rows.into_iter().take(limit as usize) {
        let sequence: i64 = row.try_get("sequence")?;
        let table_name: String = row.try_get("table_name")?;
        let table_policy = load_policy(&state.db, &table_name, "read", None).await?;
        if !is_platform_admin(&user) && !table_policy.has_applicable_allow(&user) {
            next_cursor = sequence;
            continue;
        }

        let operation: String = row.try_get("operation")?;
        let record_data: Option<SqlJson<Value>> = row.try_get("record_data")?;
        let filtered_data = if let Some(SqlJson(data)) = record_data {
            if !is_platform_admin(&user) && !table_policy.allows(&user, &data) {
                next_cursor = sequence;
                continue;
            }
            let fields = get_field_defs(&state.db, &table_name).await?;
            let field_policies =
                load_field_policies(&state.db, &table_name, "read", &fields).await?;
            Some(filter_readable_fields(
                &data,
                &table_policy,
                &field_policies,
                &user,
            ))
        } else {
            None
        };

        next_cursor = sequence;
        events.push(SyncEventView {
            sequence,
            event_id: row.try_get("event_id")?,
            source_instance_id: row.try_get("source_instance_id")?,
            protocol_version: row.try_get("protocol_version")?,
            table_name,
            record_id: row.try_get("record_id")?,
            operation,
            base_revision: row.try_get("base_revision")?,
            revision: row.try_get("revision")?,
            actor_id: row.try_get("actor_id")?,
            record_data: filtered_data,
            created_on: row.try_get("created_on")?,
        });
    }

    Ok(Json(SyncPullResponse {
        cursor,
        next_cursor,
        has_more,
        events,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auth::AuthUser, state::AppState};
    use sqlx::{
        Row, SqlitePool,
        sqlite::{SqliteConnectOptions, SqlitePoolOptions},
        types::Json as SqlJson,
    };
    use std::collections::HashSet;
    use std::str::FromStr;

    async fn test_database() -> SqlitePool {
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
        db
    }

    #[tokio::test]
    async fn record_change_events_are_versioned_and_preserve_revision_chain() {
        let db = test_database().await;
        let domain_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        let record_id = Uuid::new_v4();

        let mut tx = db.begin().await.unwrap();
        append_record_change(
            &mut tx,
            domain_id,
            "task",
            record_id,
            None,
            RecordOperation::Create,
            None,
            0,
            Some(&serde_json::json!({"short_description": "rolled back"})),
        )
        .await
        .unwrap();
        tx.rollback().await.unwrap();
        let rolled_back_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_sync_event")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(rolled_back_count, 0);

        let mut tx = db.begin().await.unwrap();
        append_record_change(
            &mut tx,
            domain_id,
            "task",
            record_id,
            None,
            RecordOperation::Create,
            None,
            0,
            Some(&serde_json::json!({"short_description": "offline work"})),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let mut tx = db.begin().await.unwrap();
        append_record_change(
            &mut tx,
            domain_id,
            "task",
            record_id,
            None,
            RecordOperation::Update,
            Some(0),
            1,
            Some(&serde_json::json!({"short_description": "updated work"})),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let mut tx = db.begin().await.unwrap();
        append_record_change(
            &mut tx,
            domain_id,
            "task",
            record_id,
            None,
            RecordOperation::Delete,
            Some(1),
            2,
            None,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let rows = sqlx::query(
            "SELECT sequence, source_instance_id, protocol_version, operation,
                    base_revision, revision, record_data
             FROM sys_sync_event ORDER BY sequence",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].try_get::<i64, _>("sequence").unwrap(), 1);
        assert_eq!(rows[1].try_get::<i64, _>("sequence").unwrap(), 2);
        assert_eq!(rows[2].try_get::<i64, _>("sequence").unwrap(), 3);
        let source_instance_id = rows[0].try_get::<Uuid, _>("source_instance_id").unwrap();
        for row in &rows {
            assert_eq!(
                row.try_get::<Uuid, _>("source_instance_id").unwrap(),
                source_instance_id
            );
            assert_eq!(row.try_get::<i32, _>("protocol_version").unwrap(), 1);
        }
        assert_eq!(rows[0].try_get::<String, _>("operation").unwrap(), "create");
        assert_eq!(rows[1].try_get::<String, _>("operation").unwrap(), "update");
        assert_eq!(rows[2].try_get::<String, _>("operation").unwrap(), "delete");
        assert_eq!(
            rows[0].try_get::<Option<i32>, _>("base_revision").unwrap(),
            None
        );
        assert_eq!(
            rows[1].try_get::<Option<i32>, _>("base_revision").unwrap(),
            Some(0)
        );
        assert_eq!(
            rows[2].try_get::<Option<i32>, _>("base_revision").unwrap(),
            Some(1)
        );
        assert_eq!(rows[0].try_get::<i32, _>("revision").unwrap(), 0);
        assert_eq!(rows[1].try_get::<i32, _>("revision").unwrap(), 1);
        assert_eq!(rows[2].try_get::<i32, _>("revision").unwrap(), 2);
        let created_data: SqlJson<Value> = rows[0].try_get("record_data").unwrap();
        let updated_data: SqlJson<Value> = rows[1].try_get("record_data").unwrap();
        let deleted_data: Option<SqlJson<Value>> = rows[2].try_get("record_data").unwrap();
        assert_eq!(created_data.0["short_description"], "offline work");
        assert_eq!(updated_data.0["short_description"], "updated work");
        assert!(deleted_data.is_none());

        assert!(
            sqlx::query("UPDATE sys_sync_event SET revision = revision WHERE sequence = 1")
                .execute(&db)
                .await
                .is_err()
        );
        assert!(
            sqlx::query("DELETE FROM sys_sync_event WHERE sequence = 1")
                .execute(&db)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn authenticated_pull_returns_cursor_window_and_filters_by_acl() {
        let db = test_database().await;
        let domain_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        let record_id = Uuid::new_v4();
        let mut tx = db.begin().await.unwrap();
        append_record_change(
            &mut tx,
            domain_id,
            "task",
            record_id,
            None,
            RecordOperation::Create,
            None,
            0,
            Some(&serde_json::json!({"short_description": "pulled work"})),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let admin_role_id: Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_role WHERE name = 'platform_admin'")
                .fetch_one(&db)
                .await
                .unwrap();
        let user = AuthUser {
            user_id: Uuid::new_v4(),
            domain_id,
            display_name: "Pull Test".to_owned(),
            role_ids: HashSet::from([admin_role_id]),
            role_names: HashSet::from(["platform_admin".to_owned()]),
            group_ids: HashSet::new(),
        };
        let response = pull_events(
            State(AppState::new(
                db,
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            )),
            axum::Extension(user),
            Query(PullQuery {
                cursor: None,
                limit: Some(100),
                table: Some("task".to_owned()),
            }),
        )
        .await
        .unwrap();

        assert_eq!(response.events.len(), 1);
        assert_eq!(response.events[0].sequence, 1);
        assert_eq!(response.next_cursor, 1);
        assert_eq!(response.events[0].record_id, record_id);
        assert_eq!(
            response.events[0].record_data.as_ref().unwrap()["short_description"],
            "pulled work"
        );
    }
}
