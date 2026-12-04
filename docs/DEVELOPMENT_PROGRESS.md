# Development Progress and AI Handoff

Last updated: 2026-12-04

This file is a living, copyable handoff for future development sessions. Update
the status and "Next work" sections when requirements or implementation change.
Do not include credentials, private customer data, or signing keys in this file.

## Product goal

Build a secure, table-centric ITSM/ITOM platform that works as a desktop/mobile
app and as a hosted API. The same records and metadata should be available to
human-built edge applications and AI clients. MCP is the current LLM
integration; the long-term goal includes smaller/quantized models and
deterministic classifier or rule-based agents that can create tables, incidents,
and other records only through validated, authorized application actions.

## Implemented foundation

- Rust 2024, Axum, Tokio, SQLx, and SQLite migrations form the backend.
- Standalone API: `cargo run`, with `DATABASE_PATH`, `BIND_ADDRESS`, and
  `JWT_SECRET` configuration. `EmbeddedApi` lets Tauri run the API in-process
  and store SQLite in the user's app-data directory.
- Logical tables/fields and JSON records, built-in metadata, custom and child
  tables, field lifecycle, CSV imports, audit records, and reference/choice
  metadata.
- Password login, JWTs, users, roles, groups, memberships, table/field ACLs,
  domain isolation, and default-deny authorization.
- Tauri UI: table list by default, 100-record pages, virtualized fixed-height
  viewport, inline editing, sorting, configurable/reordered columns, sample
  data, CSV/new-record modals, access administration, and dismissible toasts.
- Theme toggle is persisted locally. Dark mode uses a separate slate/teal
  palette with warm status colors rather than a mechanical color inversion.
  At mobile widths the sidebar becomes a compact horizontal navigation row,
  content/actions reflow, and the records viewport remains horizontally
  scrollable and fixed-height.
- Explodex SVG logo.
- MCP stdio tools/resources/prompts use the platform's authenticated API route
  and configured user's ACLs. The current helper uses a local SQLite database.
- The desktop Overview dashboard includes workspace summary metrics for
  accessible tables, visible records in the selected table, and pending writes.
- MCP exposes `pull_sync_events` for authenticated, domain-isolated, ACL-filtered
  sync change-log reads with bounded cursor, limit, and table parameters.
- MCP exposes `query_records_typed` for metadata-validated, ACL-filtered
  structured filters using eq, ne, contains, gt, gte, lt, lte, and in.
- REST and browser-demo updates enforce bounded lifecycle transitions for
  task, incident, problem, and change_request records. Closed records remain
  terminal; resolved records may return to in-progress or close.
- Added a lifecycle transition test in the Rust record suite and a Chromium
  browser-demo test covering illegal task state transitions.
- Record create/update/delete operations and CSV imports append a version-1
  sync event in the same SQLite transaction as the record mutation and audit.
  Events carry a local database identity, domain/table/record IDs, revisions,
  actor, and a full snapshot or delete tombstone. This is internal groundwork,
  not an exposed sync endpoint or offline client.
- Browser-static deployments cache table/schema/record responses in IndexedDB
  and retain a browser-local create/update/delete mutation queue. Deletes are
  removed from the visible snapshot immediately and replay through the normal
  authenticated REST endpoint after reconnect/sign-in. Replay uses stable
  idempotency keys and server acknowledgments for create/update/delete writes.
  Queued mutations survive browser restart and retry with bounded exponential
  backoff across Chromium, Firefox, and WebKit coverage.
- The Tauri desktop API bridge forwards stable `Idempotency-Key` headers for
  create/update/delete replay, matching browser and standalone HTTP behavior.
- Desktop Overview can switch from the embedded service to one custom API
  origin implementing `/health` and the Global EOD `/api/v1` contract. The
  origin is stored in local settings; tokens are in memory. Changing origins
  clears the active session. The selected local/custom mode and custom origin
  persist independently, so switching back to local stays local after restart.
- A GitHub Actions workflow is configured for Windows NSIS, Linux `.deb` and
  `.AppImage`, macOS `.dmg`, and Android arm64 debug APKs. Tagged builds create
  draft GitHub releases. A Windows installer was built locally during this
  work.
- Native CI jobs verify exactly one non-empty Windows installer, Linux DEB and
  AppImage, macOS DMG, and at least one non-empty Android APK before upload.

## Current boundaries and unverified items

- The backend, queries, and migrations are SQLite-specific. There is no
  PostgreSQL driver/storage abstraction, no horizontal database scaling, and
  no HA/failover configuration.
- Custom API mode is a single origin for the desktop UI. It requires the
  existing Global EOD API contract; it does not connect directly to arbitrary
  databases or automatically redirect the MCP helper to the remote service.
- The browser UI remains React/Vite. Static hosting and IndexedDB-backed
  snapshots plus create/update/delete write queues are implemented, including
  restart recovery coverage for Chromium, Firefox, and WebKit. CSV imports and
  administrator writes are not offline-queued.
- The record event log contains unredacted snapshots and must remain internal
  until a sync API applies domain/table/field ACLs. It has no client
  acknowledgments, device enrollment, schema-change events, merge policy, or
  conflict workflow. Database copies share the original instance ID until a
  future enrollment step gives each independent writer a distinct identity.
- The requested Navy Bluewater/AWS connection needs the actual service
  contract, endpoint, authentication method, and deployment constraints.
  Until then, do not claim Bluewater or PostgreSQL support. Keep database
  credentials server-side and require TLS for network deployments.
- The Android artifact is a debug-signed standalone APK for controlled
  installation. Repeat upgrades and database migration have not yet been
  validated; a stable organization-managed signing identity may be needed if
  updates must retain the installed app identity. macOS signing and
  notarization are also not configured.
- The new Linux/macOS/Android native workflow jobs have not yet been run in
  GitHub Actions. Verify those jobs on their actual runners before calling the
  artifacts release-ready.
- MCP covers foundational table/record operations but not the complete
  requested ITSM/ITOM tool/resource set or remote transports. A generic model
  that cannot use tools needs a separate local structured-intent adapter with
  explicit validation/confirmation; do not allow generated text to become SQL
  or bypass ACLs.
- No complete data-driven workflow engine, production incident/change
  lifecycle, catalog fulfillment, dashboards/reporting, time-series metrics,
  anomaly detection, webhook framework, discovery agents, or Kubernetes
  deployment exists yet.

## AI/classifier interoperability notes

The current integration boundary is MCP tools in an MCP-capable host. A model
does not connect directly to the desktop window or SQLite; the host invokes
tools, and the API enforces the configured account's ACLs.

The referenced
[local-hierarchical-classifier](https://github.com/leimapapa/local-hierarchical-classifier)
is a browser-based frozen text-classification app. Its README describes
ONNX/Transformers.js setup and a downloaded model, not a dependency-free
JEV-style rules engine or an MCP client. Treat it as a possible source of
classified/structured intent, not as a ready-made database connector. A future
adapter should map constrained intent output to an allowlisted MCP action,
validate required fields and confidence/abstention, ask for confirmation for
mutations, and execute through the same authenticated API. Measure its
classification quality on project-specific examples before enabling writes.

## Build and verification

- Windows desktop installer: from repo root run
  `scripts\build-desktop-windows.cmd`.
- Linux packages: from `desktop\`, run `npm ci` then
  `npm run tauri:build:linux`.
- macOS image: from `desktop\`, run `npm ci` then
  `npm run tauri:build:macos`.
- Android test APK: install JDK 17, Android platform/build tools 35, NDK
  27.2.12479018, and Rust target `aarch64-linux-android`; from `desktop\`, run
  `npm ci`, `npm run tauri -- android init --ci` once, then
  `npm run tauri:build:android:test-apk`.
- Frontend check: Node 22.23.5 and npm 10.9.9, then `npm.cmd run build` in
  `desktop\`.
- Backend checks: `cargo fmt --check` and `cargo test` at repository root.

The Windows workstation used for the last implementation does not prove that
the native Linux/macOS/Android release jobs work. GitHub Actions is the source
of truth for those platform builds.

## Verification completed 2026-12-02

- `cargo fmt --check` passes.
- `cargo test` passes: 18 passed, 0 failed. Sync tests verify create/update/
  delete event revisions, rollback behavior, immutable history, and end-to-end
  record update/delete persistence.
- `npm run build` passes TypeScript and the Vite production build.
- `npm run tauri:build` passes and creates
  `desktop/src-tauri/target/release/bundle/nsis/Global EOD Incident System_0.1.0_x64-setup.exe`
  (4.38 MiB), rebuilt with the versioned SQLite sync-event migration and
  transactional record-change capture.
- Browser smoke checks used mock data, not a production database. At mobile
  widths, the overall document stayed within the viewport while the record
  table scrolled horizontally inside its own container. Both 0-record and
  100-record pages kept the same 415px visible table viewport at the tested
  narrow width. A visible-text contrast scan in dark mode found no text below
  4.5:1 in the tested view.
- The custom API origin survived a reload and the UI returned in Custom API
  mode. Selecting This device also survived a reload independently of the
  saved custom origin. No live hosted endpoint was contacted.

## Verification completed 2026-12-03

- Standardized frontend tooling on Node 22.23.5 and npm 10.9.9. Added
  `packageManager` and `engines` metadata, a repository `.nvmrc`, exact CI Node
  versions, and a lockfileVersion 3 npm lockfile.
- Upgraded TypeScript from 6.0.3 to 7.0.2. No TypeScript API consumers were
  found, so plain `typescript@7` is the package layout.
- Added browser DELETE mutation support to the IndexedDB pending-write queue,
  including immediate removal of the deleted record from the visible offline
  snapshot and replay through the existing authenticated REST path.
- Added attempt count and last-attempt timestamp metadata to failed queued
  mutations. Failed writes remain persisted and retry after sign-in, online
  events, or the manual retry button.
- Added a shared bounded exponential backoff policy (30 seconds to 8 minutes)
  for create, update, and delete replay. Sign-in and manual retry bypass the
  backoff; automatic online retries honor the next-attempt timestamp. Mutation
  IDs and payloads remain unchanged across retries.
- Added authenticated update and delete idempotency acknowledgments using the
  browser mutation ID as `Idempotency-Key`. Replays return the stored update
  result or delete acknowledgement; conflicting payloads are rejected.
- Restored pending-write counts from IndexedDB after browser startup and API
  origin selection, so queued writes remain visible before sign-in/replay.
- Added a Playwright restart-recovery test for Chromium, Firefox, and WebKit.
  The test adds a pending mutation, reloads the app, verifies the persisted
  payload, removes it, reloads again, and verifies it remains removed.
- Chromium recovery test passes locally; GitHub Actions runs the same test in
  Chromium, Firefox, and WebKit projects.
- Browser record creates send a stable `Idempotency-Key`. The API persists
  keyed create replay state transactionally in SQLite and returns the original
  record for the same key and payload; reusing a key with a different payload
  returns HTTP 409. Create replay remains scoped by domain, account, and table.
- Added authenticated `GET /api/v1/sync/pull` with sequence cursor and limit
  parameters plus an optional table filter. Pull responses are domain-isolated
  and filter table/field ACLs before returning event snapshots.
- `npm ci && npm run build` passes on Node 22.23.5; TypeScript 7.0.2 typechecks
  and the Vite production build completes.
- `cargo fmt --check` and `cargo test` pass with 20 tests. The sync suite
  includes cursor-window and ACL-filtered pull coverage for create events.
- Mutation replay tests verify identical update keys preserve the original
  revision and delete keys remain acknowledged after the record is removed.
- `cargo fmt --check` and `cargo test` pass after create-idempotency migration
  and replay support. The focused idempotency test verifies the same key/payload
  returns the same record and a conflicting payload returns HTTP 409.

## Verification completed 2026-12-04

- Added Chromium coverage for the Overview workspace summary; the browser demo
  test verifies the summary region and accessible-table/pending-write labels
  after an administrator demo session starts.
- Added native release workflow artifact integrity checks for the Windows
  installer, Linux DEB/AppImage, macOS DMG, and Android APK outputs. Workflow
  YAML parses successfully; actual runner verification still requires the
  repository workflow to be run on GitHub Actions.
- Added native Tauri forwarding for `Idempotency-Key` on API create/update/delete
  requests, including the same 1-128-character validation used by the backend.
- Pending browser writes retain and reuse stable mutation IDs across replay;
  Tauri replay now sends those IDs to the server instead of dropping the header.
- Added the MCP `pull_sync_events` tool with cursor, limit, and optional table
  arguments; it calls the existing authenticated sync-pull API and preserves
  domain and ACL filtering.

## Next work

1. Extend sync from read-only pull into an authenticated device-enrolled push
   contract. Include acknowledgments, replay handling, per-device identity,
   schema-change events, and safe enrollment of copied databases.
2. Add browser-local explicit conflict states and schema/table change
   synchronization. Do not silently adopt last-write-wins as a universal
   conflict policy.
3. Reduce browser delivery dependencies only where it improves long-term
   maintenance: assess a standards-based client versus retaining React/Vite
   using bundle size, accessibility, offline behavior, and dependency surface.
4. Define a typed metadata-aware filter/aggregate query contract for MCP and
   smaller local models; return interpreted filters, assumptions, and
   permission-filtered evidence with each answer.
5. Validate controlled Android APK installation, repeat upgrades, and data
   migration; use stable signing only if the deployment requires recurring
   upgrades. Continue native release verification, database-provider design,
   and the remaining incident/change lifecycle, reporting, workflow, and ITOM
   work.

## Handoff rules

- Read [`../README.md`](../README.md) and
  [`architecture.md`](./architecture.md) before changing architecture.
- Preserve default-deny ACLs; REST, MCP, and any future adapters must use the
  same authorization path.
- Do not add a direct SQL tool for an LLM. Use parameterized application
  operations and allowlisted metadata.
- Keep secrets out of source, logs, screenshots, and this handoff. Do not copy
  production data into tests or model prompts.
- Update this file and the checklist in the main README when work lands.
