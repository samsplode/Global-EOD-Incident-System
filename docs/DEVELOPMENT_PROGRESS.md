# Development Progress and AI Handoff

Last updated: 2026-12-02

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
- Record create/update/delete operations and CSV imports append a version-1
  sync event in the same SQLite transaction as the record mutation and audit.
  Events carry a local database identity, domain/table/record IDs, revisions,
  actor, and a full snapshot or delete tombstone. This is internal groundwork,
  not an exposed sync endpoint or offline client.
- Desktop Overview can switch from the embedded service to one custom API
  origin implementing `/health` and the Global EOD `/api/v1` contract. The
  origin is stored in local settings; tokens are in memory. Changing origins
  clears the active session. The selected local/custom mode and custom origin
  persist independently, so switching back to local stays local after restart.
- A GitHub Actions workflow is configured for Windows NSIS, Linux `.deb` and
  `.AppImage`, macOS `.dmg`, and Android arm64 debug APKs. Tagged builds create
  draft GitHub releases. A Windows installer was built locally during this
  work.

## Current boundaries and unverified items

- The backend, queries, and migrations are SQLite-specific. There is no
  PostgreSQL driver/storage abstraction, no horizontal database scaling, and
  no HA/failover configuration.
- Custom API mode is a single origin for the desktop UI. It requires the
  existing Global EOD API contract; it does not connect directly to arbitrary
  databases or automatically redirect the MCP helper to the remote service.
- The browser UI remains React/Vite. The production assets are static, but
  static hosting, low frontend runtime size, offline browser storage, and
  disconnected record editing are not implemented.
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
- Frontend check: `npm.cmd run build` in `desktop\`.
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

## Next work

1. Specify and test sync enrollment and an authenticated pull/push contract.
   Include idempotency, cursor acknowledgments, domain/field ACL filtering,
   replay handling, and safe identity assignment to copied/offline databases.
2. Add browser-local persistence and an offline write queue, then implement
   explicit conflict states and schema/table change synchronization. Do not
   silently adopt last-write-wins as a universal conflict policy.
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
