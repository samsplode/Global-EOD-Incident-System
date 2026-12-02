# Architecture and implementation sequence

## Architecture

```text
Tauri client (Windows / macOS / Linux / Android)
        | embedded loopback API or one configured versioned API origin
Axum API (standalone service or embedded in the desktop app)
        | SQLx, parameterized SQLite queries
SQLite file (metadata, logical records, ACLs, audit, outbox)
        |
Outbox workers (workflow execution, webhooks, integrations)

MCP stdio adapter ─────────┘
  Calls the same authenticated REST router; transport-neutral dispatch allows
  a future Streamable HTTP adapter to reuse the tool/resource/prompt layer.
```

The backend is a Rust service shared by the standalone server and the embedded
desktop mode. Desktop packaging can start the API in-process and use a local
SQLite file. The desktop can instead connect to one remote API origin, which
must implement this application's versioned REST contract. Standalone
deployments use the same SQLite-backed API. This is not a storage abstraction:
the current queries and migrations depend on SQLite, so PostgreSQL, multiple
database endpoints, and failover are not supported. An AWS or Navy Bluewater
integration needs a documented service contract and a designed provider
boundary before implementation. Deployments that expose the standalone API
beyond loopback should terminate TLS at a reverse proxy or equivalent trusted
network boundary.

The Android target bundles the desktop client and embedded API, but the
current release workflow builds an installable debug APK for testing. It does
not include the MCP stdio helper or production signing configuration.

## Data model

`sys_table` and `sys_field` are the source of truth for logical tables. A
logical row lives in `sys_record`, with business values in a JSON object and
identity, domain, and audit metadata in typed columns. This avoids creating
arbitrary database tables from runtime input. `sys_choice` and reference
metadata describe constrained values and relationships. Journal entries,
audits, and asynchronous work are kept in separate append-oriented tables.

Use SQLite JSON functions and narrowly scoped expression or partial indexes
for demonstrated hot queries. Never accept SQL fragments from clients; parse
a constrained query language and bind values.
Table/field metadata validation and ACL checks must happen in shared
application services before any record operation.

## Offline synchronization foundation

Migration `0004_sync_event_log.sql` introduces a stable database instance ID
and a version-1 append-only record event log. Record creates (including CSV
imports), updates, and deletes write an event in the same SQLite transaction
as the record mutation and audit entry. Each event carries a local sequence,
event ID, source instance, domain, table and record IDs, operation, base and
resulting revisions, actor, and a full record snapshot or delete tombstone.
The sequence is a cursor for this database only; it is not a global ordering
or conflict-resolution rule.

This is persistence groundwork, not a sync implementation: there is no event
pull/push API, browser outbox, device enrollment, acknowledgment protocol,
schema-definition event stream, or merge policy yet. A copied database also
copies its instance ID, so a future sync enrollment must assign a distinct
identity to each independently writable copy before exchanging events.

Snapshots are unredacted internal data. Never expose the event table directly;
a future sync service must apply domain, table, and field ACLs and define
whether event payloads are complete snapshots or permission-filtered changes.
Event retention, local encryption, remote transport security, replay handling,
and conflict review are prerequisites for production synchronization.

## Web delivery and dependency policy

The current React/Vite client builds static assets, but its source/build still
depends on React, Vite, TypeScript, and the Tauri frontend API. Static hosting
does not make the browser client offline-capable or remove build-time
dependencies. Prefer browser standards for future offline storage and service
worker behavior; add no framework or runtime dependency unless it materially
reduces total maintenance risk. Keep the lockfile authoritative and use clean,
locked installs in release builds. Any future framework migration should
preserve the current accessible, responsive UI and be justified by measured
bundle/build/dependency improvements.

## Authorization and MCP invariants

Authentication establishes a user and domain. Roles are loaded server-side;
client-supplied role or domain claims are not trusted as authorization. ACL
evaluation is default-deny, with explicit deny taking precedence over allow.
Record and field ACLs and domain scope apply identically to REST and MCP.
MCP tools are adapters to application operations, not a privileged database
interface. Resource reads must use the same filtering as record reads.

The migration stores ACL condition JSON as data; a safe, typed condition
evaluator and JWT validation are required before exposing record routes. Do
not interpret condition data as SQL or executable code.

## Delivery sequence

1. Core schema and service bootstrap (this increment).
2. Metadata validation and table/field administration.
3. Authentication, domain scoping, and default-deny ACL evaluation.
4. Dynamic CRUD, reference resolution, query parsing, and audit writes.
5. Incident, change, and CMDB workflows through shared services.
6. MCP stdio tools/resources/prompts with REST-enforced ACLs (implemented).
7. Outbox workers, webhooks, reports, metrics, and dashboards.
8. Additional MCP transports, remote API/provider adapters, Tauri mobile
   packaging, production signing, and deployment manifests.

## Custom table and edge client path

An administrator will define a logical table in `sys_table`, add validated
fields in `sys_field`, then assign ACLs. The table API resolves the metadata
and stores records in `sys_record`; no database DDL is needed per custom table.
The administrator API exposes `GET/POST /api/v1/admin/tables`; table creation
accepts an optional extendable parent and field definitions. Child tables
inherit parent fields while storing their own records. Choice values are added
to `sys_choice` in the same transaction. Record-page sorting validates the
requested field against the table schema and read ACL before building its
allowlisted SQLite JSON sort expression.

Administrators can list and create fields at
`/api/v1/admin/tables/{table}/fields`; metadata includes custom, active, and
protected flags. Archiving uses `DELETE
/api/v1/admin/tables/{table}/fields/{field}` to mark a custom field inactive,
never deleting metadata or JSON record values. Archived fields are excluded
from active record schemas, while names remain reserved across parent/child
tables. Custom-field archive protection can be toggled with `PATCH` on the
field resource, and `POST .../{field}/restore` reactivates an archived field
when no conflicting active field exists in its inheritance hierarchy.
Built-in fields remain non-archivable.
An edge client uses the versioned REST API and never connects directly to the
database. The API contract and authentication flow should be published before
building third-party clients.

## Current status

This repository contains the SQLite migrations and an Axum API with
authentication, role/group ACL enforcement, metadata-driven CRUD, atomic CSV
imports, custom table and child-table creation, ACL-filtered sorting, and audit
writes. Its `global-eod-incident-system-mcp` stdio executable provides record tools, protected
resources, and ITSM prompts by dispatching through that same authenticated API
router. SQLx applies migrations automatically and enforces SQLite foreign
keys. `global_eod_incident_system::EmbeddedApi` starts the same API on an
available loopback port for embedding; `cargo run` starts the standalone
server. SQLite files are created at
`data/global_eod_incident_system.sqlite3` by default, with `DATABASE_PATH` and
`BIND_ADDRESS` overrides for standalone operation. The desktop app uses a new
Tauri identifier and data path; on first startup it creates an online SQLite
snapshot from the previous desktop database if the new path does not exist.

The current custom API setting is client-side endpoint selection only. It
persists one API origin, clears the active session when changed, and stores no
credentials in the URL. The MCP executable currently opens its configured
SQLite file independently; it does not inherit the desktop's selected API
origin.
