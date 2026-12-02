use serde_json::Value;
use sqlx::{Row, SqlitePool, types::Json};
use uuid::Uuid;

use crate::{api_error::ApiError, auth::AuthUser};

#[derive(Clone, Debug)]
pub struct AclRule {
    effect: String,
    role_id: Option<Uuid>,
    group_id: Option<Uuid>,
    condition: Value,
}

#[derive(Clone, Debug)]
pub struct AccessPolicy {
    rules: Vec<AclRule>,
}

impl AccessPolicy {
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn has_applicable_allow(&self, user: &AuthUser) -> bool {
        self.rules
            .iter()
            .any(|rule| rule.effect == "allow" && subject_matches(rule, user))
    }

    pub fn allows(&self, user: &AuthUser, data: &Value) -> bool {
        is_platform_admin(user) || evaluate_rules(&self.rules, user, data)
    }
}

pub fn is_platform_admin(user: &AuthUser) -> bool {
    user.role_names.contains("platform_admin")
}

pub async fn load_policy(
    db: &SqlitePool,
    table: &str,
    operation: &str,
    field: Option<&str>,
) -> Result<AccessPolicy, ApiError> {
    let rows = sqlx::query(
        "SELECT effect, role_id, group_id, condition
         FROM sys_acl
         WHERE table_name = $1
           AND operation = $2
           AND (field_name = $3 OR (field_name IS NULL AND $3 IS NULL))
           AND active = TRUE",
    )
    .bind(table)
    .bind(operation)
    .bind(field)
    .fetch_all(db)
    .await?;

    let rules = rows
        .into_iter()
        .map(|row| {
            let Json(condition) = row.try_get::<Json<Value>, _>("condition")?;
            Ok(AclRule {
                effect: row.try_get("effect")?,
                role_id: row.try_get("role_id")?,
                group_id: row.try_get("group_id")?,
                condition,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(AccessPolicy { rules })
}

pub fn ensure_access(policy: &AccessPolicy, user: &AuthUser, data: &Value) -> Result<(), ApiError> {
    if policy.allows(user, data) {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

pub fn can_read_field(
    table_policy: &AccessPolicy,
    field_policy: Option<&AccessPolicy>,
    user: &AuthUser,
    data: &Value,
) -> bool {
    match field_policy {
        Some(policy) if !policy.rules.is_empty() => policy.allows(user, data),
        _ => table_policy.allows(user, data),
    }
}

pub fn filter_readable_fields(
    data: &Value,
    table_policy: &AccessPolicy,
    field_policies: &std::collections::HashMap<String, AccessPolicy>,
    user: &AuthUser,
) -> Value {
    let Some(object) = data.as_object() else {
        return Value::Object(serde_json::Map::new());
    };

    Value::Object(
        object
            .iter()
            .filter(|(field, _)| {
                can_read_field(table_policy, field_policies.get(*field), user, data)
            })
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect(),
    )
}

pub fn field_write_allowed(
    table_policy: &AccessPolicy,
    field_policy: Option<&AccessPolicy>,
    user: &AuthUser,
    data: &Value,
) -> bool {
    can_read_field(table_policy, field_policy, user, data)
}

fn evaluate_rules(rules: &[AclRule], user: &AuthUser, data: &Value) -> bool {
    let mut allowed = false;
    for rule in rules {
        if !subject_matches(rule, user) || !condition_matches(&rule.condition, data) {
            continue;
        }
        if rule.effect == "deny" {
            return false;
        }
        if rule.effect == "allow" {
            allowed = true;
        }
    }
    allowed
}

fn subject_matches(rule: &AclRule, user: &AuthUser) -> bool {
    rule.role_id
        .is_some_and(|role_id| user.role_ids.contains(&role_id))
        || rule
            .group_id
            .is_some_and(|group_id| user.group_ids.contains(&group_id))
}

fn condition_matches(condition: &Value, data: &Value) -> bool {
    let Some(conditions) = condition.as_object() else {
        return false;
    };
    conditions
        .iter()
        .all(|(field, expected)| data.get(field).is_some_and(|actual| actual == expected))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn test_user(role_id: Uuid, group_id: Uuid) -> AuthUser {
        AuthUser {
            user_id: Uuid::new_v4(),
            domain_id: Uuid::new_v4(),
            display_name: "Test User".to_owned(),
            role_ids: HashSet::from([role_id]),
            role_names: HashSet::from(["incident_agent".to_owned()]),
            group_ids: HashSet::from([group_id]),
        }
    }

    fn rule(effect: &str, role_id: Option<Uuid>, group_id: Option<Uuid>) -> AclRule {
        AclRule {
            effect: effect.to_owned(),
            role_id,
            group_id,
            condition: Value::Object(serde_json::Map::new()),
        }
    }

    #[test]
    fn access_is_default_deny_and_group_membership_can_allow() {
        let role_id = Uuid::new_v4();
        let group_id = Uuid::new_v4();
        let user = test_user(role_id, group_id);

        assert!(!AccessPolicy { rules: vec![] }.allows(&user, &Value::Null));
        assert!(
            AccessPolicy {
                rules: vec![rule("allow", None, Some(group_id))]
            }
            .allows(&user, &Value::Null)
        );
    }

    #[test]
    fn matching_deny_overrides_role_or_group_allow() {
        let role_id = Uuid::new_v4();
        let group_id = Uuid::new_v4();
        let user = test_user(role_id, group_id);
        let policy = AccessPolicy {
            rules: vec![
                rule("allow", Some(role_id), None),
                rule("deny", None, Some(group_id)),
            ],
        };

        assert!(!policy.allows(&user, &Value::Null));
    }

    #[test]
    fn conditions_match_record_values_exactly() {
        let role_id = Uuid::new_v4();
        let group_id = Uuid::new_v4();
        let user = test_user(role_id, group_id);
        let condition = serde_json::json!({"state": "open"});
        let policy = AccessPolicy {
            rules: vec![AclRule {
                effect: "allow".to_owned(),
                role_id: Some(role_id),
                group_id: None,
                condition,
            }],
        };

        assert!(policy.allows(&user, &serde_json::json!({"state": "open"})));
        assert!(!policy.allows(&user, &serde_json::json!({"state": "closed"})));
    }
}
