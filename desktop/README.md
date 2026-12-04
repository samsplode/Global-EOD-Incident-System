# Global EOD Incident System Desktop

This Tauri 2 desktop client checks the configured API's `/health` endpoint,
authenticates with a local account, and provides metadata-driven record entry,
built-in demo data, CSV import, record editing, and administrator screens for
users, roles, groups, and ACLs. The table workspace is the default view after
sign-in; create and import actions open modal dialogs. Select a row to edit it;
fields and changes follow the API's field-level permissions. Success and error
feedback appears in dismissible floating notifications, without shifting the
workspace layout. The packaged app starts the Rust API inside the desktop
process, stores data in a per-user SQLite database, and includes an MCP helper
for connecting AI clients; no separate server or database installation is
required. From **Overview**, select **Custom API** to use a remote service
implementing the Global EOD versioned REST API. Only one API origin is
supported; PostgreSQL, endpoint failover, and AWS/Bluewater provider
integration are not implemented.

## Run as a static browser client

From this directory, run `npm run build` and publish the generated `dist/`
directory to a static web host. The production build uses relative asset URLs,
includes a web manifest, and caches its app shell with a service worker. Service
workers require HTTPS, except on localhost. React and Vite remain source/build
dependencies; they are bundled into the static assets.

The browser client defaults its API origin to the web app's origin. For a
same-origin deployment, reverse-proxy `/health` and `/api/v1/` to the API. For a
separate API origin, configure the API server's `CORS_ALLOWED_ORIGINS` with the
exact comma-separated web origins, for example
`https://web.example.com,https://admin.example.com`; wildcard origins are not
accepted. The browser client requires an existing API account; first-admin
setup remains a desktop/API deployment operation.

In the browser, table lists, schemas, and record pages are cached in IndexedDB
per API origin and account. Record creates and updates that fail due to network
connectivity are saved to a durable local queue and retried after reconnect or
the next sign-in. Authorized record deletes are also queued and the record is
removed from the browser-visible snapshot immediately. Bearer tokens are not
persisted, so offline queued writes cannot be replayed until a user signs in
again. CSV imports and admin changes are not queued. Delivery is best-effort
at-least-once: a connection loss after the server commits a write but before its
acknowledgement can cause a duplicate or replay edge case; idempotency is not
implemented yet. Queue entries persist their last error, attempt count, last
attempt timestamp, and next-attempt timestamp. Create, update, and delete replay
uses a shared 30-second-to-8-minute exponential backoff. Sign-in and manual
retry bypass the wait. Clearing site data also clears its offline snapshots and
queued writes. The local cache contains
ACL-filtered business data and queued payloads in the browser profile; use only
trusted devices and clear site data when that local copy should be removed.
Offline snapshots cannot reflect permission changes made on the server.
After a browser restart, the selected API origin restores the pending-write
count from IndexedDB before sign-in, so queued writes remain visible.
Run `npm run test:browser:offline -- --project=chromium` locally after installing
Playwright browsers. GitHub Actions runs the same IndexedDB reload test in
Chromium, Firefox, and WebKit.
Each browser record create carries a stable Idempotency-Key, and the API stores
the keyed result transactionally so a retried create returns the original record
instead of creating a duplicate.
Browser updates and deletes also carry stable mutation IDs as Idempotency-Key
headers. Replayed updates return their stored acknowledgement and replays of
deletes remain successful without applying the delete twice.

## Windows prerequisites

- Node.js 22.23.5 and npm 10.9.9 (the repository `.nvmrc` pins Node 22.23.5)
- Rust stable with the MSVC Windows target
- Visual Studio 2022 Build Tools with **Desktop development with C++** and a
  Windows SDK
- NSIS (the installer bundle target)
- WebView2 Runtime (the app bundle uses the WebView2 bootstrapper if needed)

## Develop

From this directory:

```powershell
npm.cmd install
npm.cmd run tauri:dev
```

Run `npm.cmd run tauri:dev`. The app creates its local SQLite database and
starts its API automatically. On first launch, create the administrator in the
setup form; passwords must contain at least 12 characters. The database is
stored as `global_eod_incident_system.sqlite3` in the operating system's
per-user application data directory. On first startup after the product rename,
the app snapshots the previous `com.snowclone.desktop/snowclone.sqlite3`
database into this new location, retaining the original database as a backup.

The desktop stores the bearer token only in application memory; signing out or
closing the app clears the session. Record and ACL enforcement is performed by
the embedded API. CSV imports are limited to 1 MiB and 1,000 rows and are
atomic. The sample CSV is in `samples\cmdb_ci.csv`; **Add sample data** also
adds demo rows for common task, CMDB, knowledge, and alert tables.

Table lists show up to 100 records per page with Previous/Next navigation.
The list viewport keeps a constant height and virtualizes rows as you scroll,
including on empty or short pages. Use the sun/moon button in the top bar to
switch between light and dark themes; the dark palette uses distinct slate,
teal, and status colors rather than inverting light colors. Your choice is
saved on this computer. At phone widths the sidebar becomes a horizontal
navigation bar, page content and controls reflow, and the record table scrolls
horizontally within its fixed-height viewport. The Explodex logo appears in the
sidebar and workspace heading.
Editable fields can be changed directly in a row; only fields allowed by the
active ACL can be edited. The top-bar table search accepts commands such as
`incident.list` and offers accessible tables as suggestions.
Use **Configure columns** to add or remove readable fields from the list; column
choices and order are saved per user and table. Select visible fields and use
**Move up** / **Move down** to set their order. Click a field heading to sort
ascending, then click it again to sort descending; sorting applies across pages.

Administrators can create standalone or child tables from **Access control** >
**Table metadata**. Child tables inherit their parent's fields; custom fields
and choice options are stored in metadata and use the standard records API.
In **Manage table fields**, administrators can add fields to existing tables,
protect custom fields from archiving, and archive or restore them. Archiving
hides the field from forms and schemas but preserves its metadata and existing
record values; names remain reserved throughout the inheritance hierarchy.
Built-in fields cannot be archived. Assign table and field ACLs before granting
other roles access.

## Build the Windows installer

From the repository root, double-click `scripts\build-desktop-windows.cmd`, or
run it from a terminal. The script initializes the Visual Studio build
environment, runs the Tauri release build, and copies the NSIS installer to
`dist\`. To invoke the PowerShell build directly, use a Visual Studio Developer
PowerShell with the C++ toolchain loaded:

```powershell
.\scripts\build-desktop-windows.ps1
```

The generated setup executable is a per-user Windows desktop installer. It
includes the Rust API, SQLite runtime, and MCP helper; no separate server or
database installation is required. The MCP helper uses the same local database
as the desktop app.

## Build other platforms

The root README lists prerequisites and commands for Linux, macOS, and
Android. The desktop package scripts are:

- `npm run tauri:build:linux` for Linux `.deb` and `.AppImage` bundles.
- `npm run tauri:build:macos` for a macOS `.dmg` (not signed/notarized).
- `npm run tauri -- android init --ci` once, then
  `npm run tauri:build:android:test-apk` for an arm64 debug APK suitable for
  device testing. This is not a production-signed Android release.

The GitHub Actions workflow builds on native Windows, Linux, macOS, and Android
toolchain runners. Android does not bundle the MCP helper. Use a hosted API
with Android until a remote MCP adapter is implemented.

## Connect an AI client

Follow the step-by-step [MCP setup guide in the main README](../README.md#connect-an-llm-to-the-app-mcp)
to connect Claude Code, VS Code, or another MCP-compatible client. It explains
how to create a dedicated account, grant only the needed table access, and
write natural-language requests to create incidents, records, and tables.
