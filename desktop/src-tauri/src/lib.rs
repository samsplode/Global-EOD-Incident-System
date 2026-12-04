#[tauri::command]
async fn check_api(api_url: String) -> Result<ApiHealth, String> {
    let mut health_url = parse_api_origin(&api_url)?;
    health_url.set_path("/health");

    let response = api_client()?
        .get(health_url)
        .send()
        .await
        .map_err(|_| "Could not reach the API. Confirm that the server is running.".to_owned())?
        .error_for_status()
        .map_err(|error| {
            format!(
                "The API returned HTTP {}.",
                error.status().map_or(0, |status| status.as_u16())
            )
        })?;

    response
        .json::<ApiHealth>()
        .await
        .map_err(|_| "The API returned an invalid health response.".to_owned())
}

#[derive(serde::Serialize)]
struct ApiResponse {
    status: u16,
    body: String,
}

#[tauri::command]
async fn request_api(
    api_url: String,
    method: String,
    path: String,
    query: Option<String>,
    token: Option<String>,
    body: Option<String>,
    content_type: Option<String>,
    idempotency_key: Option<String>,
) -> Result<ApiResponse, String> {
    if !path.starts_with("/api/v1/")
        || path.contains("..")
        || path.contains('?')
        || path.contains('#')
        || path.contains('\\')
    {
        return Err("API requests must use a versioned API path.".to_owned());
    }
    if query.as_ref().is_some_and(|query| {
        query.len() > 256
            || query
                .chars()
                .any(|character| character.is_control() || matches!(character, '#' | '\\'))
    }) {
        return Err("API query parameters are invalid.".to_owned());
    }

    let method = match method.as_str() {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PATCH" => reqwest::Method::PATCH,
        "DELETE" => reqwest::Method::DELETE,
        _ => return Err("Unsupported API request method.".to_owned()),
    };

    let mut url = parse_api_origin(&api_url)?;
    url.set_path(&path);
    url.set_query(query.as_deref());
    let mut request = api_client()?.request(method, url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(idempotency_key) = idempotency_key {
        if idempotency_key.len() > 128
            || !idempotency_key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(
                "Idempotency-Key must contain 1 to 128 ASCII letters, digits, '-' or '_'"
                    .to_owned(),
            );
        }
        request = request.header("Idempotency-Key", idempotency_key);
    }
    if let Some(body) = body {
        request = request.body(body);
        let content_type = content_type.unwrap_or_else(|| "application/json".to_owned());
        if !matches!(
            content_type.as_str(),
            "application/json" | "text/csv; charset=utf-8"
        ) {
            return Err("Unsupported API request content type.".to_owned());
        }
        request = request.header(reqwest::header::CONTENT_TYPE, content_type);
    }

    let mut response = request
        .send()
        .await
        .map_err(|_| "Could not reach the API. Confirm that the server is running.".to_owned())?;
    let status = response.status().as_u16();
    if response
        .content_length()
        .is_some_and(|length| length > 2_000_000)
    {
        return Err("The API response exceeded the 2 MiB client limit.".to_owned());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read the API response.".to_owned())?
    {
        if bytes.len() + chunk.len() > 2_000_000 {
            return Err("The API response exceeded the 2 MiB client limit.".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body =
        String::from_utf8(bytes).map_err(|_| "The API returned a non-text response.".to_owned())?;
    Ok(ApiResponse { status, body })
}

fn parse_api_origin(api_url: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(api_url.trim())
        .map_err(|_| "Enter a valid API base URL.".to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "Use an HTTP(S) API origin without credentials, path, query, or fragment.".to_owned(),
        );
    }
    Ok(url)
}

fn api_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not initialize the API client.".to_owned())
}

#[derive(serde::Deserialize, serde::Serialize)]
struct ApiHealth {
    status: HealthStatus,
    database: DatabaseStatus,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum HealthStatus {
    Ok,
    Degraded,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum DatabaseStatus {
    Ok,
    Unavailable,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("global_eod_incident_system.sqlite3");
            let legacy_db_path = app
                .path()
                .resolve(
                    "com.snowclone.desktop/snowclone.sqlite3",
                    BaseDirectory::LocalData,
                )?;
            let embedded_api =
                tauri::async_runtime::block_on(
                    global_eod_incident_system::EmbeddedApi::start_with_legacy_database(
                        &db_path,
                        &legacy_db_path,
                    ),
                )
                    .map_err(std::io::Error::other)?;
            app.manage(embedded_api);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            check_api,
            request_api,
            local_api_url,
            needs_admin_setup,
            create_initial_admin
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
use tauri::{Manager, State, path::BaseDirectory};

#[tauri::command]
fn local_api_url(api: State<'_, global_eod_incident_system::EmbeddedApi>) -> String {
    api.base_url().to_owned()
}

#[tauri::command]
async fn needs_admin_setup(
    api: State<'_, global_eod_incident_system::EmbeddedApi>,
) -> Result<bool, String> {
    api.needs_admin_setup().await
}

#[tauri::command]
async fn create_initial_admin(
    api: State<'_, global_eod_incident_system::EmbeddedApi>,
    username: String,
    password: String,
) -> Result<(), String> {
    api.create_initial_admin(username, password).await
}
