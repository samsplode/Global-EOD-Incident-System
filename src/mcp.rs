use std::io;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

const MAX_MESSAGE_BYTES: usize = 1_048_576;
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const RESOURCE_SCHEME: &str = "global-eod-incident-system";

struct McpServer {
    app: Router,
    access_token: String,
}

impl McpServer {
    async fn authenticate(app: Router, username: &str, password: &str) -> Result<Self, String> {
        let response = call_api(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(json!({
                "username": username,
                "password": password,
            })),
        )
        .await?;
        if !response.status.is_success() {
            return Err(format!(
                "MCP login failed: {}",
                api_error_message(&response.body, response.status)
            ));
        }
        let access_token = response
            .body
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| "Login response did not contain an access token.".to_owned())?
            .to_owned();
        Ok(Self { app, access_token })
    }

    async fn handle(&self, request: Value) -> Option<Value> {
        let Some(object) = request.as_object() else {
            return Some(json_rpc_error(Value::Null, -32600, "Invalid Request"));
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return Some(json_rpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request",
            ));
        };
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(json_rpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request",
            ));
        }
        let id = id?;
        let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false },
                    "prompts": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "global-eod-incident-system",
                    "title": "Global EOD Incident System",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": "Use the available tools to work with Global EOD Incident System tables. All operations run as the configured user and enforce the platform's table, field, record, and domain access controls."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => self.call_tool(&params).await,
            "resources/list" => self.list_resources().await,
            "resources/templates/list" => Ok(json!({
                "resourceTemplates": [
                    {
                        "uriTemplate": "global-eod-incident-system://tables/{table}/schema",
                        "name": "Table schema",
                        "description": "ACL-filtered metadata schema for a table.",
                        "mimeType": "application/json"
                    },
                    {
                        "uriTemplate": "global-eod-incident-system://tables/{table}/records/{record_id}",
                        "name": "Table record",
                        "description": "ACL-filtered record from a table.",
                        "mimeType": "application/json"
                    }
                ]
            })),
            "resources/read" => self.read_resource(&params).await,
            "prompts/list" => Ok(json!({ "prompts": prompt_definitions() })),
            "prompts/get" => get_prompt(&params),
            _ => return Some(json_rpc_error(id, -32601, "Method not found")),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(message) => json_rpc_error(id, -32602, &message),
        })
    }

    async fn call_tool(&self, params: &Value) -> Result<Value, String> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "Tool name is required.".to_owned())?;
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let result = match name {
            "list_tables" => {
                self.request_json(Method::GET, "/api/v1/tables", None, None)
                    .await
            }
            "get_table_schema" => {
                let table = table_argument(&arguments)?;
                self.request_json(
                    Method::GET,
                    &format!("/api/v1/tables/{}/schema", encode_path_segment(table)),
                    None,
                    None,
                )
                .await
            }
            "query_records" => {
                let table = table_argument(&arguments)?;
                let limit = integer_argument(&arguments, "limit", 100, 1, 100)?;
                let offset = integer_argument(&arguments, "offset", 0, 0, 100_000)?;
                let mut query = format!("limit={limit}&offset={offset}");
                if let Some(sort_by) = arguments.get("sort_by").and_then(Value::as_str) {
                    query.push_str("&sort_by=");
                    query.push_str(&encode_query_component(sort_by));
                }
                if let Some(direction) = arguments.get("sort_direction").and_then(Value::as_str) {
                    if !matches!(direction, "asc" | "desc") {
                        return Err("sort_direction must be 'asc' or 'desc'.".to_owned());
                    }
                    query.push_str("&sort_direction=");
                    query.push_str(direction);
                }
                self.request_json(
                    Method::GET,
                    &format!(
                        "/api/v1/tables/{}/records/page?{query}",
                        encode_path_segment(table)
                    ),
                    None,
                    None,
                )
                .await
            }
            "query_records_typed" => {
                let table = table_argument(&arguments)?;
                let limit = integer_argument(&arguments, "limit", 100, 1, 100)?;
                let offset = integer_argument(&arguments, "offset", 0, 0, 100_000)?;
                let filters = arguments
                    .get("filters")
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                let query = json!({
                    "filters": filters,
                    "limit": limit,
                    "offset": offset
                });
                self.request_json(
                    Method::POST,
                    &format!(
                        "/api/v1/tables/{}/records/query",
                        encode_path_segment(table)
                    ),
                    None,
                    Some(query),
                )
                .await
            }
            "pull_sync_events" => {
                let cursor = integer_argument(&arguments, "cursor", 0, 0, i64::MAX)?;
                let limit = integer_argument(&arguments, "limit", 100, 1, 500)?;
                let mut query = format!("cursor={cursor}&limit={limit}");
                if let Some(table) = arguments.get("table").and_then(Value::as_str) {
                    let table = validate_table(table)?;
                    query.push_str("&table=");
                    query.push_str(&encode_query_component(table));
                }
                self.request_json(Method::GET, "/api/v1/sync/pull", Some(&query), None)
                    .await
            }
            "create_table" => {
                let definition = arguments
                    .as_object()
                    .filter(|value| {
                        value.contains_key("name")
                            && value.contains_key("label")
                            && value.contains_key("plural_label")
                            && value.contains_key("fields")
                    })
                    .cloned()
                    .ok_or_else(|| {
                        "A table definition with name, label, plural_label, and fields is required."
                            .to_owned()
                    })?;
                self.request_json(
                    Method::POST,
                    "/api/v1/admin/tables",
                    None,
                    Some(Value::Object(definition)),
                )
                .await
            }
            "get_record" => {
                let table = table_argument(&arguments)?;
                let record_id = record_id_argument(&arguments)?;
                self.request_json(
                    Method::GET,
                    &format!(
                        "/api/v1/tables/{}/records/{}",
                        encode_path_segment(table),
                        encode_path_segment(record_id)
                    ),
                    None,
                    None,
                )
                .await
            }
            "create_record" => {
                let table = table_argument(&arguments)?;
                let data = arguments
                    .get("data")
                    .filter(|value| value.is_object())
                    .cloned()
                    .ok_or_else(|| "data must be a JSON object.".to_owned())?;
                self.request_json(
                    Method::POST,
                    &format!("/api/v1/tables/{}/records", encode_path_segment(table)),
                    None,
                    Some(data),
                )
                .await
            }
            "update_record" => {
                let table = table_argument(&arguments)?;
                let record_id = record_id_argument(&arguments)?;
                let patch = arguments
                    .get("data")
                    .filter(|value| value.is_object())
                    .cloned()
                    .ok_or_else(|| "data must be a JSON object.".to_owned())?;
                self.request_json(
                    Method::PATCH,
                    &format!(
                        "/api/v1/tables/{}/records/{}",
                        encode_path_segment(table),
                        encode_path_segment(record_id)
                    ),
                    None,
                    Some(patch),
                )
                .await
            }
            "delete_record" => {
                let table = table_argument(&arguments)?;
                let record_id = record_id_argument(&arguments)?;
                self.request_json(
                    Method::DELETE,
                    &format!(
                        "/api/v1/tables/{}/records/{}",
                        encode_path_segment(table),
                        encode_path_segment(record_id)
                    ),
                    None,
                    None,
                )
                .await
            }
            _ => return Err(format!("Unknown tool '{name}'.")),
        };
        Ok(match result {
            Ok(value) => tool_result(value, false),
            Err(error) => tool_result(Value::String(error), true),
        })
    }

    async fn list_resources(&self) -> Result<Value, String> {
        let tables = self
            .request_json(Method::GET, "/api/v1/tables", None, None)
            .await?;
        let tables = tables
            .as_array()
            .ok_or_else(|| "Table API returned an invalid response.".to_owned())?;
        let mut resources = vec![json!({
            "uri": format!("{RESOURCE_SCHEME}://tables"),
            "name": "Accessible tables",
            "description": "Tables available to the configured user.",
            "mimeType": "application/json"
        })];
        for item in tables {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            resources.push(json!({
                "uri": format!("{RESOURCE_SCHEME}://tables/{name}/schema"),
                "name": format!("{} schema", item.get("label").and_then(Value::as_str).unwrap_or(name)),
                "description": "ACL-filtered table schema.",
                "mimeType": "application/json"
            }));
            if item.get("can_read").and_then(Value::as_bool) == Some(true)
                && matches!(name, "incident" | "change_request" | "alert")
            {
                resources.push(json!({
                    "uri": format!("{RESOURCE_SCHEME}://tables/{name}/records"),
                    "name": format!("Current {} records", item.get("plural_label").and_then(Value::as_str).unwrap_or(name)),
                    "description": "First page of currently accessible records; use query_records for pagination.",
                    "mimeType": "application/json"
                }));
            }
        }
        Ok(json!({ "resources": resources }))
    }

    async fn read_resource(&self, params: &Value) -> Result<Value, String> {
        let uri = params
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| "Resource URI is required.".to_owned())?;
        let (method, path) = if uri == format!("{RESOURCE_SCHEME}://tables") {
            (Method::GET, "/api/v1/tables".to_owned())
        } else if let Some(rest) = uri.strip_prefix(&format!("{RESOURCE_SCHEME}://tables/")) {
            let segments: Vec<_> = rest.split('/').collect();
            match segments.as_slice() {
                [table, "schema"] => (
                    Method::GET,
                    format!(
                        "/api/v1/tables/{}/schema",
                        encode_path_segment(validate_table(table)?)
                    ),
                ),
                [table, "records"] => (
                    Method::GET,
                    format!(
                        "/api/v1/tables/{}/records/page?limit=100&offset=0",
                        encode_path_segment(validate_table(table)?)
                    ),
                ),
                [table, "records", record_id] => (
                    Method::GET,
                    format!(
                        "/api/v1/tables/{}/records/{}",
                        encode_path_segment(validate_table(table)?),
                        encode_path_segment(validate_record_id(record_id)?)
                    ),
                ),
                _ => return Err("Unsupported Global EOD Incident System resource URI.".to_owned()),
            }
        } else {
            return Err("Unsupported Global EOD Incident System resource URI.".to_owned());
        };
        let value = self.request_json(method, &path, None, None).await?;
        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "application/json",
                "text": serde_json::to_string_pretty(&value)
                    .map_err(|error| format!("Could not encode resource: {error}"))?
            }]
        }))
    }

    async fn request_json(
        &self,
        method: Method,
        path: &str,
        query: Option<&str>,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let path = match query {
            Some(query) => format!("{path}?{query}"),
            None => path.to_owned(),
        };
        let response = call_api(&self.app, method, &path, Some(&self.access_token), body).await?;
        if !response.status.is_success() {
            return Err(api_error_message(&response.body, response.status));
        }
        Ok(response.body)
    }
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}

async fn call_api(
    app: &Router,
    method: Method,
    path: &str,
    access_token: Option<&str>,
    body: Option<Value>,
) -> Result<ApiResponse, String> {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(access_token) = access_token {
        request = request.header("authorization", format!("Bearer {access_token}"));
    }
    let body = match body {
        Some(body) => {
            request = request.header("content-type", "application/json");
            Body::from(
                serde_json::to_vec(&body)
                    .map_err(|error| format!("Could not encode API request: {error}"))?,
            )
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(
            request
                .body(body)
                .map_err(|error| format!("Could not build API request: {error}"))?,
        )
        .await
        .map_err(|error| format!("API request failed: {error}"))?;
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2_000_000)
        .await
        .map_err(|error| format!("Could not read API response: {error}"))?;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    Ok(ApiResponse { status, body })
}

fn api_error_message(body: &Value, status: StatusCode) -> String {
    body.get("error")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Global EOD Incident System API returned HTTP {status}."))
}

fn tool_definitions() -> Value {
    let object = |properties: Value, required: Vec<&str>| {
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    };
    json!([
        {
            "name": "list_tables",
            "description": "List tables accessible to the configured user.",
            "inputSchema": object(json!({}), vec![])
        },
        {
            "name": "create_table",
            "description": "Create a standalone or child table and its fields. Requires platform_admin; newly created tables are otherwise inaccessible until ACLs are configured.",
            "inputSchema": object(json!({
                "name": { "type": "string", "pattern": "^[a-z][a-z0-9_]{1,62}$" },
                "label": { "type": "string" },
                "plural_label": { "type": "string" },
                "description": { "type": "string" },
                "parent_table": { "type": ["string", "null"], "description": "Optional existing extendable parent table." },
                "is_extendable": { "type": "boolean", "default": true },
                "fields": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 128,
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "label": { "type": "string" },
                            "field_type": {
                                "type": "string",
                                "enum": ["string", "integer", "decimal", "boolean", "uuid", "reference", "choice", "datetime", "date", "json", "journal"]
                            },
                            "max_length": { "type": ["integer", "null"] },
                            "mandatory": { "type": "boolean", "default": false },
                            "read_only": { "type": "boolean", "default": false },
                            "is_protected": { "type": "boolean", "default": false },
                            "reference_table": { "type": ["string", "null"] },
                            "choices": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "value": { "type": "string" },
                                        "label": { "type": "string" }
                                    },
                                    "required": ["value", "label"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["name", "label", "field_type"],
                        "additionalProperties": false
                    }
                }
            }), vec!["name", "label", "plural_label", "fields"])
        },
        {
            "name": "get_table_schema",
            "description": "Get the ACL-filtered schema and writable fields for a table.",
            "inputSchema": object(json!({
                "table": { "type": "string", "description": "Logical table name, such as incident." }
            }), vec!["table"])
        },
        {
            "name": "query_records",
            "description": "Read an ACL-filtered page of records. Use the table schema to discover valid and readable fields.",
            "inputSchema": object(json!({
                "table": { "type": "string" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 100 },
                "offset": { "type": "integer", "minimum": 0, "maximum": 100000, "default": 0 },
                "sort_by": { "type": "string" },
                "sort_direction": { "type": "string", "enum": ["asc", "desc"] }
            }), vec!["table"])
        },
        {
            "name": "query_records_typed",
            "description": "Query ACL-visible records with metadata-typed filters and assumptions. Supports eq, ne, contains, gt, gte, lt, lte, and in.",
            "inputSchema": object(json!({
                "table": { "type": "string" },
                "filters": {
                    "type": "array",
                    "maxItems": 32,
                    "items": {
                        "type": "object",
                        "properties": {
                            "field": { "type": "string" },
                            "operator": { "type": "string", "enum": ["eq", "ne", "contains", "gt", "gte", "lt", "lte", "in"] },
                            "value": {}
                        },
                        "required": ["field", "operator", "value"],
                        "additionalProperties": false
                    }
                },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 100 },
                "offset": { "type": "integer", "minimum": 0, "maximum": 100000, "default": 0 }
            }), vec!["table"])
        },
        {
            "name": "pull_sync_events",
            "description": "Pull domain-isolated, ACL-filtered record change events from the sync cursor.",
            "inputSchema": object(json!({
                "cursor": { "type": "integer", "minimum": 0, "default": 0 },
                "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 100 },
                "table": { "type": "string", "description": "Optional logical table name." }
            }), vec![])
        },
        {
            "name": "get_record",
            "description": "Read one record by sys_id, subject to record, field, and domain ACLs.",
            "inputSchema": object(json!({
                "table": { "type": "string" },
                "record_id": { "type": "string", "format": "uuid" }
            }), vec!["table", "record_id"])
        },
        {
            "name": "create_record",
            "description": "Create a record. The API validates the table schema, mandatory fields, domain, and create ACLs.",
            "inputSchema": object(json!({
                "table": { "type": "string" },
                "data": { "type": "object", "description": "Record field values keyed by metadata field name." }
            }), vec!["table", "data"])
        },
        {
            "name": "update_record",
            "description": "Update supplied fields on one record. Only fields permitted by update ACLs can be changed.",
            "inputSchema": object(json!({
                "table": { "type": "string" },
                "record_id": { "type": "string", "format": "uuid" },
                "data": { "type": "object", "minProperties": 1, "description": "Fields to change." }
            }), vec!["table", "record_id", "data"])
        },
        {
            "name": "delete_record",
            "description": "Delete a record if the configured user has delete access. This action is destructive.",
            "inputSchema": object(json!({
                "table": { "type": "string" },
                "record_id": { "type": "string", "format": "uuid" }
            }), vec!["table", "record_id"])
        }
    ])
}

fn prompt_definitions() -> Value {
    json!([
        {
            "name": "incident_triage",
            "description": "Guide evidence-based triage of an incident using authorized Global EOD Incident System records.",
            "arguments": [
                { "name": "incident_id", "description": "Incident sys_id to triage.", "required": true }
            ]
        },
        {
            "name": "change_risk_assessment",
            "description": "Assess change risk from the change record and authorized operational context.",
            "arguments": [
                { "name": "change_id", "description": "Change request sys_id.", "required": true }
            ]
        },
        {
            "name": "root_cause_analysis",
            "description": "Develop a cautious root-cause analysis from incident and problem evidence.",
            "arguments": [
                { "name": "record_id", "description": "Incident or problem sys_id.", "required": true },
                { "name": "table", "description": "Either incident or problem.", "required": true }
            ]
        },
        {
            "name": "capacity_planning",
            "description": "Review authorized CMDB and alert records for capacity planning signals.",
            "arguments": []
        }
    ])
}

fn get_prompt(params: &Value) -> Result<Value, String> {
    let name = required_string(params, "name")?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let prompt = match name {
        "incident_triage" => {
            let id = required_string(&arguments, "incident_id")?;
            format!(
                "Triage incident {id}. First call get_record for table incident and this record_id. Use the returned authorized data only. Summarize impact, urgency, symptoms, known affected configuration items, and missing facts. Suggest next diagnostic steps and a concise work note, but do not claim to resolve or update the incident without explicit user confirmation."
            )
        }
        "change_risk_assessment" => {
            let id = required_string(&arguments, "change_id")?;
            format!(
                "Assess change request {id}. First call get_record for table change_request and this record_id. Review its authorized schedule, risk, scope, and related operational records that are available. Explain evidence, likely impact, mitigations, and uncertainties. Do not approve or modify the change."
            )
        }
        "root_cause_analysis" => {
            let id = required_string(&arguments, "record_id")?;
            let table = required_string(&arguments, "table")?;
            if !matches!(table, "incident" | "problem") {
                return Err("table must be incident or problem.".to_owned());
            }
            format!(
                "Analyze {table} record {id}. Retrieve it with get_record, then use query_records for relevant authorized records. Separate observations from hypotheses, identify evidence gaps, and propose verification steps. Do not invent causal evidence."
            )
        }
        "capacity_planning" => "Review authorized cmdb_ci and alert data. Use query_records with bounded pages, state the time/data coverage available, identify capacity signals versus confirmed facts, and list follow-up measurements needed before recommending a change.".to_owned(),
        _ => return Err(format!("Unknown prompt '{name}'.")),
    };
    Ok(json!({
        "description": format!("Global EOD Incident System {name} workflow prompt."),
        "messages": [{
            "role": "user",
            "content": { "type": "text", "text": prompt }
        }]
    }))
}

fn required_string<'a>(object: &'a Value, name: &str) -> Result<&'a str, String> {
    object
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{name} must be a non-empty string."))
}

fn table_argument(arguments: &Value) -> Result<&str, String> {
    validate_table(required_string(arguments, "table")?)
}

fn validate_table(table: &str) -> Result<&str, String> {
    let bytes = table.as_bytes();
    if (2..=63).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
    {
        Ok(table)
    } else {
        Err("table must be a valid lowercase table name.".to_owned())
    }
}

fn record_id_argument(arguments: &Value) -> Result<&str, String> {
    validate_record_id(required_string(arguments, "record_id")?)
}

fn validate_record_id(record_id: &str) -> Result<&str, String> {
    uuid::Uuid::parse_str(record_id)
        .map(|_| record_id)
        .map_err(|_| "record_id must be a valid UUID.".to_owned())
}

fn integer_argument(
    arguments: &Value,
    name: &str,
    default: i64,
    min: i64,
    max: i64,
) -> Result<i64, String> {
    let value = match arguments.get(name) {
        None => default,
        Some(value) => value
            .as_i64()
            .ok_or_else(|| format!("{name} must be an integer."))?,
    };
    if !(min..=max).contains(&value) {
        return Err(format!("{name} must be between {min} and {max}."));
    }
    Ok(value)
}

fn encode_path_segment(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

fn encode_query_component(value: &str) -> String {
    encode_path_segment(value)
}

fn tool_result(value: Value, is_error: bool) -> Value {
    let text = match value {
        Value::String(value) => value,
        value => serde_json::to_string_pretty(&value)
            .unwrap_or_else(|error| format!("Could not encode tool result: {error}")),
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error
    })
}

fn json_rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

pub async fn run_stdio(app: Router, username: String, password: String) -> Result<(), String> {
    let server = McpServer::authenticate(app, &username, &password).await?;
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let mut input = BufReader::new(stdin);
    let mut output = tokio::io::BufWriter::new(stdout);
    let mut buffer = Vec::new();

    loop {
        let Some(within_limit) = read_mcp_message(&mut input, &mut buffer)
            .await
            .map_err(|error| format!("Could not read MCP input: {error}"))?
        else {
            break;
        };
        if !within_limit {
            write_json_line(
                &mut output,
                &json_rpc_error(Value::Null, -32600, "MCP message exceeds 1 MiB"),
            )
            .await?;
            continue;
        }
        let request = match serde_json::from_slice::<Value>(&buffer) {
            Ok(request) => request,
            Err(error) => {
                write_json_line(
                    &mut output,
                    &json_rpc_error(Value::Null, -32700, &format!("Parse error: {error}")),
                )
                .await?;
                continue;
            }
        };
        if let Some(response) = server.handle(request).await {
            write_json_line(&mut output, &response).await?;
        }
    }
    Ok(())
}

async fn read_mcp_message<R: AsyncBufRead + Unpin>(
    input: &mut R,
    buffer: &mut Vec<u8>,
) -> io::Result<Option<bool>> {
    buffer.clear();
    let mut too_large = false;
    loop {
        let available = input.fill_buf().await?;
        if available.is_empty() {
            return Ok(if buffer.is_empty() && !too_large {
                None
            } else {
                Some(!too_large)
            });
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let consumed = newline.map_or(available.len(), |index| index + 1);
        if !too_large {
            if buffer.len().saturating_add(consumed) > MAX_MESSAGE_BYTES {
                too_large = true;
                buffer.clear();
            } else {
                buffer.extend_from_slice(&available[..consumed]);
            }
        }
        input.consume(consumed);
        if newline.is_some() {
            return Ok(Some(!too_large));
        }
    }
}

async fn write_json_line(
    output: &mut tokio::io::BufWriter<tokio::io::Stdout>,
    value: &Value,
) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(value)
        .map_err(|error| format!("Could not encode MCP response: {error}"))?;
    bytes.push(b'\n');
    output
        .write_all(&bytes)
        .await
        .map_err(|error| format!("Could not write MCP response: {error}"))?;
    output
        .flush()
        .await
        .map_err(|error| format!("Could not flush MCP response: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sqlx::{
        SqlitePool,
        sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    };
    use std::str::FromStr;

    #[tokio::test]
    async fn mcp_lists_tools_and_uses_acl_enforced_record_api() {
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
        crate::auth::create_initial_admin(
            &db,
            "mcp-test-admin".to_owned(),
            "a-long-mcp-test-password".to_owned(),
        )
        .await
        .unwrap();
        let app = crate::api_router(
            crate::state::AppState::new(
                db.clone(),
                "test-jwt-secret-with-at-least-32-bytes".to_owned(),
            ),
            tower_http::cors::CorsLayer::new(),
        );
        let server =
            McpServer::authenticate(app.clone(), "mcp-test-admin", "a-long-mcp-test-password")
                .await
                .unwrap();
        let listed_tools = server
            .handle(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/list",
                "params": {}
            }))
            .await
            .unwrap();
        assert_eq!(
            listed_tools["result"]["tools"].as_array().unwrap().len(),
            10
        );
        let created_table = server
            .call_tool(&json!({
                "name": "create_table",
                "arguments": {
                    "name": "u_mcp_notes",
                    "label": "MCP Note",
                    "plural_label": "MCP Notes",
                    "description": "Notes created through the MCP server.",
                    "is_extendable": false,
                    "fields": [{
                        "name": "title",
                        "label": "Title",
                        "field_type": "string",
                        "max_length": 120,
                        "mandatory": true
                    }]
                }
            }))
            .await
            .unwrap();
        assert_eq!(created_table["isError"], false);
        let created_table_data: Value =
            serde_json::from_str(created_table["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(created_table_data["name"], "u_mcp_notes");
        let created = server
            .call_tool(&json!({
                "name": "create_record",
                "arguments": {
                    "table": "cmdb_ci",
                    "data": { "name": "mcp-test-server", "ci_class": "server" }
                }
            }))
            .await
            .unwrap();
        assert_eq!(created["isError"], false);
        let created_record: Value =
            serde_json::from_str(created["content"][0]["text"].as_str().unwrap()).unwrap();
        let record_id = created_record["sys_id"].as_str().unwrap();
        let typed_query = server
            .call_tool(&json!({
                "name": "query_records_typed",
                "arguments": {
                    "table": "cmdb_ci",
                    "filters": [{
                        "field": "name",
                        "operator": "contains",
                        "value": "mcp-test"
                    }],
                    "limit": 100,
                    "offset": 0
                }
            }))
            .await
            .unwrap();
        assert_eq!(typed_query["isError"], false);
        let typed_query_data: Value =
            serde_json::from_str(typed_query["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(typed_query_data["matched_count"], 1);
        let pulled = server
            .call_tool(&json!({
                "name": "pull_sync_events",
                "arguments": { "cursor": 0, "limit": 100, "table": "cmdb_ci" }
            }))
            .await
            .unwrap();
        assert_eq!(pulled["isError"], false);
        let pulled_events: Value =
            serde_json::from_str(pulled["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(!pulled_events["events"].as_array().unwrap().is_empty());
        let fetched = server
            .call_tool(&json!({
                "name": "get_record",
                "arguments": { "table": "cmdb_ci", "record_id": record_id }
            }))
            .await
            .unwrap();
        assert_eq!(fetched["isError"], false);
        let fetched_record: Value =
            serde_json::from_str(fetched["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(fetched_record["data"]["name"], "mcp-test-server");
        let denied = server
            .call_tool(&json!({
                "name": "create_record",
                "arguments": {
                    "table": "missing_table",
                    "data": { "name": "not-created" }
                }
            }))
            .await
            .unwrap();
        assert_eq!(denied["isError"], true);
        let domain_id: uuid::Uuid =
            sqlx::query_scalar("SELECT sys_id FROM sys_domain WHERE name = 'default'")
                .fetch_one(&db)
                .await
                .unwrap();
        let password_hash = crate::auth::hash_password("a-long-limited-password".to_owned())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO sys_user (domain_id, username, display_name, password_hash)
             VALUES ($1, 'mcp-limited-user', 'MCP Limited User', $2)",
        )
        .bind(domain_id)
        .bind(password_hash)
        .execute(&db)
        .await
        .unwrap();
        let limited_server =
            McpServer::authenticate(app, "mcp-limited-user", "a-long-limited-password")
                .await
                .unwrap();
        let no_access = limited_server
            .call_tool(&json!({
                "name": "create_record",
                "arguments": {
                    "table": "cmdb_ci",
                    "data": { "name": "should-not-be-created", "ci_class": "server" }
                }
            }))
            .await
            .unwrap();
        assert_eq!(no_access["isError"], true);
        let no_table_access = limited_server
            .call_tool(&json!({
                "name": "create_table",
                "arguments": {
                    "name": "u_denied_table",
                    "label": "Denied Table",
                    "plural_label": "Denied Tables",
                    "fields": [{
                        "name": "title",
                        "label": "Title",
                        "field_type": "string"
                    }]
                }
            }))
            .await
            .unwrap();
        assert_eq!(no_table_access["isError"], true);
    }

    #[test]
    fn path_encoding_does_not_allow_segment_injection() {
        assert_eq!(
            encode_path_segment("incident/records"),
            "incident%2Frecords"
        );
        assert_eq!(encode_path_segment("u_custom"), "u_custom");
        assert!(validate_table("../admin").is_err());
        assert!(validate_record_id("not-a-uuid").is_err());
    }

    #[tokio::test]
    async fn oversized_stdio_frame_is_discarded_without_losing_next_message() {
        let mut input_bytes = vec![b'x'; MAX_MESSAGE_BYTES + 1];
        input_bytes.extend_from_slice(b"\n{}\n");
        let mut input = BufReader::new(input_bytes.as_slice());
        let mut buffer = Vec::new();
        assert_eq!(
            read_mcp_message(&mut input, &mut buffer).await.unwrap(),
            Some(false)
        );
        assert_eq!(
            read_mcp_message(&mut input, &mut buffer).await.unwrap(),
            Some(true)
        );
        assert_eq!(buffer, b"{}\n");
    }

    #[test]
    fn prompts_reject_invalid_table_names() {
        assert!(
            get_prompt(&json!({
                "name": "root_cause_analysis",
                "arguments": { "record_id": "id", "table": "sys_user" }
            }))
            .is_err()
        );
    }
}
