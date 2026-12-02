//! Internal change log for synchronization. Stored record snapshots are unredacted;
//! do not expose this table without applying the same ACLs as record reads.

use serde_json::Value;
use sqlx::{Sqlite, Transaction, types::Json as SqlJson};
use uuid::Uuid;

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

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{
        Row, SqlitePool,
        sqlite::{SqliteConnectOptions, SqlitePoolOptions},
        types::Json as SqlJson,
    };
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
}
