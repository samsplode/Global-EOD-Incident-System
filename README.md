# Global EOD Incident System

Rust-native, metadata-driven ITSM/ITOM platform foundation.

## Current foundation

- SQLite core metadata, logical-record, identity, ACL, audit, and journal
  schema: [`migrations/0001_platform_core.sql`](./migrations/0001_platform_core.sql)
- Versioned local record change-log schema:
  [`migrations/0004_sync_event_log.sql`](./migrations/0004_sync_event_log.sql)
- Authentication, group memberships, roles, and starter ACL policies:
  [`migrations/0002_auth_groups_acl.sql`](./migrations/0002_auth_groups_acl.sql)
- Architecture and security invariants: [`docs/architecture.md`](./docs/architecture.md)
- Axum API with local-account login, JWT authentication, metadata-driven record
  CRUD, atomic CSV import, and administrator endpoints for users, groups,
  memberships, role assignments, and ACLs.
- Tauri desktop client with health check, login, manual record entry, CSV
  import, built-in demo records, per-record field editing, and access-control
  screens.
- GitHub Pages browser demo with a simulated REST API and persistent IndexedDB
  workspace. It starts as a demo administrator and supports sample data,
  record CRUD, custom tables/fields, and the access-control screens without a
  hosted database. Demo permissions and authentication are illustrative only;
  this is not a production security boundary or the Rust API.
- MCP stdio server with tools, ACL-filtered resources, and ITSM workflow
  prompts. MCP calls authenticate as a configured Global EOD Incident System user and execute
  through the same REST router and authorization checks as the desktop/API.

This is an early platform foundation, not a complete ITSM product. Workflow
execution, reporting, and the full incident/change experience remain future
work.

## Requested feature checklist

This tracks the original platform goals and follow-up requests. See the
editable [development progress and AI handoff](./docs/DEVELOPMENT_PROGRESS.md)
for current architecture, limitations, and next steps.

### Complete foundations

- [x] Table-centric metadata, custom/child tables, dynamic records, and CSV
  import.
- [x] Embedded SQLite for desktop and a standalone SQLite-backed Axum API.
- [x] Local accounts, roles, groups, table/field ACLs, domain scope, and audit
  records.
- [x] Desktop lists with pagination, virtual scrolling, inline field updates,
  configurable columns, sorting, modals, dismissible toasts, and sample data.
- [x] Light/dark theme selection, Explodex branding, and narrow-screen layout.
- [x] MCP stdio tools, resources, and prompts using the local API's
  authorization path.
- [x] Desktop can use the embedded API or one custom versioned API origin;
  that origin is saved locally and changing it clears the current session.
- [x] Record create, update, delete, and CSV-import writes append a versioned
  change event in the same SQLite transaction as the record and audit write.

### Requested work that needs continued development

- [ ] Build a dependency-minimized static web client. A static browser/PWA
  runtime is in place, but the UI still uses React and Vite. The browser demo
  runs locally; connecting the browser client to the production API still
  requires a reachable API service.
  - [x] Add a browser runtime, relative static asset paths, installable web
    manifest, and offline-cached application shell.
  - [ ] Replace the React/Vite client implementation and verify the full
    browser deployment workflow.
- [x] Add a browser-local data store and durable offline write queue, with
  restart/recovery behavior verified on supported browsers.
  - [x] Add an administrator demo backed by IndexedDB that simulates the
    versioned API contract for local table, field, record, CSV, and admin
    workflows on static hosting.
  - [x] Cache authenticated table/schema/record-page responses in IndexedDB
      and queue record creates/updates/deletes for replay after reconnect and
      sign-in.
  - [x] Queue delete operations for replay after reconnect and remove deleted
    records from the browser-visible offline snapshot while they are pending.
  - [x] Verify that an IndexedDB snapshot and pending update survive a browser
    page reload in Chromium.
  - [x] Record replay failures with attempt counts and timestamps in the
    durable IndexedDB queue; queued writes retry after sign-in or an online
    event and remain retained until acknowledged by the API.
  - [x] Use one bounded exponential retry policy for create, update, and delete
    writes. Manual retry and sign-in bypass the backoff; online events respect
    it. Durable mutation IDs and payloads remain stable across retries.
  - [x] Add server idempotency acknowledgments for create, update, and delete
    record writes. Stable mutation keys are reused across browser replay.
  - [x] Forward stable `Idempotency-Key` headers through the native Tauri API
    bridge, so create/update/delete replay uses the same server acknowledgment
    contract in desktop and browser builds.
  - [x] Restore the pending-write count and queue banner after a browser
    restart using the selected API origin.
  - [x] Verify restart/recovery across Chromium, Firefox, and WebKit with an
    automated Playwright IndexedDB reload test run in GitHub Actions.
- [ ] Define authenticated sync pull/push, per-device identity, acknowledgments,
  idempotency, domain/field ACL filtering, and schema-change events. The new
  local event log is internal only and is not exposed as a sync API.
  - [x] Browser record creates send a stable Idempotency-Key; the API stores
    create replay state in SQLite and returns the same created record for a
    repeated key and payload. Reuse with a different payload is rejected.
  - [x] Add `GET /api/v1/sync/pull?cursor=<sequence>&limit=<1-500>&table=<name>`
    for authenticated, domain-isolated, ACL-filtered change-log reads. Results
    advance a sequence cursor and include create/update/delete event snapshots.
- [ ] Define and test deterministic merge/conflict handling for concurrent
  record edits, deletes, table definitions, and field definitions. A copied
  database must be enrolled as a distinct sync node before its events can be
  exchanged.
- [ ] Define a typed, metadata-aware query language for natural-language
  filters and aggregates, with query assumptions and permission-filtered
  results returned for verification.
  - [x] Add structured, metadata-validated REST and MCP record filters with
    `eq`, `ne`, `contains`, `gt`, `gte`, `lt`, `lte`, and `in` operators.
- [ ] Run and verify the new native Windows, Linux, macOS, and Android CI build
  jobs. Windows has a local installer build; the other new native jobs have
  not yet been run.
  - [x] Add post-build artifact integrity checks for every native CI job.
- [ ] Validate the Android debug APK as a standalone sideloaded app in a
  controlled setting, including installation, data migration, and repeat
  upgrades. Use a stable organization-managed signing identity if recurring
  APK updates need to retain the installed app identity.
- [ ] Add PostgreSQL/storage-provider support. The current backend is
  SQLite-specific; remote desktop mode connects to a compatible API, not
  directly to PostgreSQL or an AWS database.
- [ ] Define and implement the requested Navy Bluewater/AWS integration after
  its endpoint, authentication, deployment, and data-contract details are
  known. Multi-endpoint routing and failover are not implemented.
- [ ] Add complete incident, change, catalog, CMDB, and workflow processes,
  including data-driven business rules and external callbacks.
  - [x] Enforce bounded lifecycle state transitions for tasks, incidents,
    problems, and change requests in both REST and browser-demo updates.
- [ ] Add reporting, dashboards, time-series metrics, anomaly hooks, and
  operational discovery/monitoring agents.
  - [x] Show accessible-table, selected-table record, and pending-write counts
    in the logged-in Overview dashboard.
- [ ] Expand MCP coverage and add remote MCP transports, provider adapters,
  and integration tests against multiple MCP hosts.
- [ ] Add a safe natural-language/structured-action bridge for models that
  cannot call MCP directly, including small quantized models and deterministic
  rule/classifier approaches.
- [ ] Configure stable Android signing if controlled APK upgrades need to
  retain app identity; configure macOS signing/notarization if required, and
  validate each platform's upgrade, database migration, and recovery paths.

## Run

Requires Rust edition 2024; no external database server is needed. Run
`cargo run` to create/migrate the SQLite database and start the API. By default
the database file is `data/global_eod_incident_system.sqlite3` relative to the working directory
and the server listens on `127.0.0.1:8080`. Override these with
`DATABASE_PATH` and `BIND_ADDRESS`. Set `JWT_SECRET` to a stable secret of at
least 32 bytes to preserve JWT validity across restarts; otherwise a random
secret is generated for each process.

On first startup, provide `BOOTSTRAP_ADMIN_USERNAME` and
`BOOTSTRAP_ADMIN_PASSWORD` (at least 12 characters). The initial administrator
is created in the `default` domain. Subsequent startups do not require these
credentials once an active administrator exists. Migrations run automatically.
Request `GET /health` to check the API and database.

The backend is also available as a Rust library. `global_eod_incident_system::EmbeddedApi::start(&path).await`
creates/migrates the SQLite file and starts the REST API on loopback at an
available port. Use `base_url()` to connect; `needs_admin_setup().await` and
`create_initial_admin(username, password).await` provide explicit first-run
account setup without hardcoded credentials.

The API uses bearer JWTs from `POST /api/v1/auth/login`. `/api/v1/tables` and
the `/api/v1/tables/{table}` schema, records, CRUD, and `import/csv` endpoints
enforce table and field ACLs. Administrator endpoints are under
`/api/v1/admin`; access is limited to `platform_admin`. ACL evaluation is
default-deny, deny rules override allows, and group memberships inherit group
roles. Record data is isolated by domain.

CSV files use metadata field names as headers. Imports are all-or-nothing and
limited to 1 MiB and 1,000 data rows; invalid, unknown, read-only, or
unauthorized fields reject the full file. See the example
[`samples/cmdb_ci.csv`](./samples/cmdb_ci.csv). The desktop's **Add sample
data** action adds demo rows for configuration items, tasks, problems, changes,
knowledge articles, and alerts. Use **Edit** on a row to change fields inline;
only fields permitted by the active ACL are editable, and only changed fields
are submitted. Keep passwords, JWT secrets, and database credentials out of
source control and logs.

The desktop record list is paginated in batches of 100, uses a fixed-height
virtual-scroll viewport, and supports inline editing for ACL-authorized fields.
Use the top-bar table search with a command such as `incident.list` to open a
table directly. The API also exposes
`GET /api/v1/tables/{table}/records/page?limit=100&offset=0`, which returns a
`records` array and the next authorized-record offset when another page exists.
The same endpoint supports `sort_by` and `sort_direction=asc|desc`; sorting is
restricted to readable metadata fields. Platform administrators can create
standalone or child tables with `GET/POST /api/v1/admin/tables`; child tables
inherit parent fields and custom metadata is stored without runtime database
DDL.

## Connect an LLM to the app (MCP)

MCP is the connection that lets an AI client use the same tables as the
desktop app. The AI client starts a small local helper program; the helper
opens the app's SQLite database and checks every request using the account you
configure. The helper and database stay on your computer. If you choose a
cloud-based model, the records it reads may be sent to that model as part of
the conversation; use a local model if those records must stay on-device.

> **Local model or Claude Code?** Choose an MCP-compatible chat client. If you
> want a local model, select one in an MCP-capable host such as VS Code with a
> local-model extension. Ollama or another model by itself is not an MCP
> client. Claude Code uses the Claude model configured for Claude Code; it is
> a different choice from running a local model.

### One-time setup

1. Install and open Global EOD Incident System. Sign in, or create the first
   administrator when prompted.
2. In **Access control**, create a separate user such as `mcp-agent` with a
   unique password. Do not put your everyday admin password in an LLM config.
3. Give this user the roles and table/field ACLs it needs:
   - To create or update records, allow those operations only on the tables and
     fields it should manage.
   - To create new tables, the MCP account must have the `platform_admin` role.
     This role has broad administrator access. Newly created tables use
     default-deny access; configure their ACLs before using them with other
     accounts.
4. Keep the desktop app installed. The Windows installer includes the MCP
   helper at
   `%LOCALAPPDATA%\Global EOD Incident System\resources\bin\global-eod-incident-system-mcp.exe`.
   The helper and desktop app use the same database. Start the desktop app at
   least once so its database exists.

On Windows, the desktop database file is normally
`%LOCALAPPDATA%\com.globaleod.incidentsystem\global_eod_incident_system.sqlite3`.
If you installed the app to a different folder or use a custom database
location, use those actual paths below. The old
`com.snowclone.desktop/snowclone.sqlite3` database is snapshotted to the new
location on the first renamed-app launch; the original is retained.

### Connect with Claude Code on Windows

Install Claude Code and make sure its `claude` command works in PowerShell.
Then copy these commands and enter the MCP account password when prompted:

```powershell
$mcp = Join-Path $env:LOCALAPPDATA "Global EOD Incident System\resources\bin\global-eod-incident-system-mcp.exe"
$database = Join-Path $env:LOCALAPPDATA "com.globaleod.incidentsystem\global_eod_incident_system.sqlite3"
$password = Read-Host "Password for mcp-agent"
claude mcp add --scope user --transport stdio --env "DATABASE_PATH=$database" --env "GLOBAL_EOD_MCP_USERNAME=mcp-agent" --env "GLOBAL_EOD_MCP_PASSWORD=$password" global-eod-incident-system -- $mcp
Remove-Variable password
claude mcp get global-eod-incident-system
```

The final command should show the server as connected. Start or restart Claude
Code and enter `/mcp` to see its tools. To remove the connection later, run:

```powershell
claude mcp remove global-eod-incident-system --scope user
```

Claude Code stores the configured MCP environment on your computer. Protect
your Windows login and use a unique MCP password with only the permissions
needed for your tasks.

### Connect with VS Code or another MCP client

For VS Code, open the **MCP: Open User Configuration** command and add the
following. Replace `YOUR_WINDOWS_NAME` with your Windows account folder. VS
Code asks for the password instead of saving it in this JSON:

```json
{
  "servers": {
    "global-eod-incident-system": {
      "type": "stdio",
      "command": "C:\\Users\\YOUR_WINDOWS_NAME\\AppData\\Local\\Global EOD Incident System\\resources\\bin\\global-eod-incident-system-mcp.exe",
      "args": [],
      "env": {
        "DATABASE_PATH": "C:\\Users\\YOUR_WINDOWS_NAME\\AppData\\Local\\com.globaleod.incidentsystem\\global_eod_incident_system.sqlite3",
        "GLOBAL_EOD_MCP_USERNAME": "mcp-agent",
        "GLOBAL_EOD_MCP_PASSWORD": "${input:globalEodMcpPassword}"
      }
    }
  },
  "inputs": [
    {
      "type": "promptString",
      "id": "globalEodMcpPassword",
      "description": "Password for the mcp-agent account",
      "password": true
    }
  ]
}
```

Save the configuration, restart the chat session, and approve/enable the
server if VS Code asks. Select your local model in the chat model picker if
you want to use one. For a different MCP-compatible client, add a **local
stdio server** with the same executable and the three environment variables
shown above.

### What to ask the AI

Use ordinary language. For example:

- “Show me the five newest incidents and summarize their priority and state.”
- “Create an incident for the email service being unavailable to the finance
  team. Check the incident fields first and ask me for any required details
  you still need.”
- “Create a table called `u_vendors` with a required name, a contact email,
  and an active yes/no field.” (Requires `platform_admin`.)
- “Add a new vendor record for Northwind Services with contact email
  `support@example.com`.”
- “Update incident `<sys_id>` with this work note: …”

The AI can list tables, inspect field definitions, read permitted records, and
create, update, or delete records. It can also create standalone or child
tables with fields. Ask it to confirm before making consequential changes;
deleting records is destructive. If an operation is denied, ask an
administrator to review the MCP user's ACLs instead of sharing an admin
password.

### For developers

The Windows desktop installer builds and includes the MCP executable. To
rebuild it from source, run `npm.cmd run tauri:build` in `desktop\`; this
builds the UI, packages the MCP server, and creates the NSIS installer. To
build only the MCP server, run this from the repository root:

```powershell
cargo build --release --bin global-eod-incident-system-mcp
```

The executable uses stdio and reads `DATABASE_PATH`,
`GLOBAL_EOD_MCP_USERNAME`, and `GLOBAL_EOD_MCP_PASSWORD`. For the standalone
server, `DATABASE_PATH` may point to a database file; when it is omitted the
default is `data/global_eod_incident_system.sqlite3`, and an old
`data/snowclone.sqlite3` is snapshotted if needed.

The tools include `list_tables`, `create_table`, `get_table_schema`,
`query_records`, `query_records_typed`, `pull_sync_events`, `get_record`, `create_record`,
`update_record`, and `delete_record`. Resources and prompts are also available. Every operation
uses the platform API and the configured user's identity, so table, field,
record, and domain access controls apply equally to MCP and the desktop.
The MCP method/tool/resource layer is separate from stdio framing so future
transports can reuse its dispatch and authorization path.

## Configure a remote API or database deployment

The desktop app defaults to its embedded API and local SQLite file. Open
**Overview → Custom API** to connect to one hosted API origin. The origin is
saved in local settings, while logins/tokens are not; changing it clears the
current session. The endpoint must implement this application's
`/health` and versioned `/api/v1` REST contract, including its authentication,
metadata, records, and ACL behavior.

The server process still owns database connections and credentials. Do not put
database credentials in the client or expose a database port to LLMs. For
network deployments, use HTTPS and a trusted TLS-terminating reverse proxy.
The standalone backend currently supports SQLite only, and the MCP helper
currently opens the local SQLite database. Configuring a custom desktop API
does not automatically redirect the MCP helper to that service.

An AWS deployment can host the compatible API, but the current SQLite backend
is a single-instance design: use protected persistent storage and backups, and
do not treat a shared SQLite file as a highly available, multi-instance
database. PostgreSQL, endpoint pools/failover, and the Navy Bluewater service
are not implemented. Those require a storage/provider adapter and the
Bluewater service's documented API, authentication, and data contract.

## Build desktop and Android applications

The native release workflow is
[`build-desktop-releases.yml`](./.github/workflows/build-desktop-releases.yml).
Push to `main`, push a `v*` tag, or run **Build desktop and Android releases**
manually from GitHub Actions. Native runners upload artifacts for Windows,
Linux, macOS, and Android; tag builds create a draft GitHub release. Newly
added CI jobs still need their first successful run.

## Deploy the browser app to GitHub Pages

In the repository's **Settings → Pages**, set **Build and deployment → Source**
to **GitHub Actions**. The
[`deploy-pages.yml`](./.github/workflows/deploy-pages.yml) workflow builds
`desktop/dist` and deploys it on pushes to `main`; it can also be started with
**Run workflow** from the Actions tab. The Vite build uses relative asset URLs,
so it works at the repository's GitHub Pages project-site path.

GitHub Pages hosts only the browser app shell, not the Rust API or database.
To sign in and use data features, host a compatible API separately, configure
its `CORS_ALLOWED_ORIGINS` with the Pages site's origin, then open
**Overview → Custom API** in the deployed app and enter that API origin.

### Prerequisites

- Windows: Rust stable/MSVC, Visual Studio C++ Build Tools and Windows SDK,
  plus NSIS.
- Linux: Rust stable, Node.js 22.23.5/npm 10.9.9, and Tauri's WebKitGTK/GTK development
  packages (the CI workflow installs these on Ubuntu 22.04).
- macOS: Rust stable, Node.js 22.23.5/npm 10.9.9, and Xcode Command Line Tools.
- Android: JDK 17, Android SDK platform/build tools 35, Android NDK
  27.2.12479018, Rust's `aarch64-linux-android` target, and Node.js
  22.23.5/npm 10.9.9.

### Build locally

- **Windows desktop installer:** double-click
  `scripts\build-desktop-windows.cmd`; the NSIS installer is copied to `dist\`.
- **Linux desktop packages:** from `desktop\`, run `npm ci` followed by
  `npm run tauri:build:linux` to create `.deb` and `.AppImage` bundles.
- **macOS desktop image:** from `desktop\`, run `npm ci` followed by
  `npm run tauri:build:macos` to create a `.dmg`. Code signing and notarization
  are not configured.
- **Android installable test APK:** after installing the Android prerequisites,
  from `desktop\` run `npm ci`, `npm run tauri -- android init --ci` once, then
  `npm run tauri:build:android:test-apk`. The debug APK is written below
  `src-tauri\gen\android\app\build\outputs\apk\`. It is intended for device
  testing; production publishing needs a persistent signing key and protected
  CI secrets.

The Android APK does not contain the MCP helper. Use a hosted API from Android;
a remote MCP adapter for that API remains future work. See
[`desktop/README.md`](./desktop/README.md) for the UI and desktop runtime
details.

## Build the standalone API

No external database server is needed. Run `cargo run` to create/migrate the
SQLite database and start the API. By default the database file is
`data/global_eod_incident_system.sqlite3` relative to the working directory
and the server listens on `127.0.0.1:8080`. Override these with
`DATABASE_PATH` and `BIND_ADDRESS`. Set `JWT_SECRET` to a stable secret of at
least 32 bytes to preserve JWT validity across restarts; otherwise a random
secret is generated for each process.

On first startup, provide `BOOTSTRAP_ADMIN_USERNAME` and
`BOOTSTRAP_ADMIN_PASSWORD` (at least 12 characters). The initial administrator
is created in the `default` domain. Subsequent startups do not require these
credentials once an active administrator exists. Migrations run automatically.
Request `GET /health` to check the API and database.

Existing API server bundles are still available:

- Windows: `scripts\build-windows.cmd` creates a ZIP install bundle in `dist\`.
- Linux: `bash scripts/build-linux.sh` creates a `tar.gz` install bundle in
  `dist/`.
