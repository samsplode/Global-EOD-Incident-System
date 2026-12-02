CREATE TABLE sys_sync_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    instance_id UUID NOT NULL UNIQUE,
    protocol_version INTEGER NOT NULL CHECK (protocol_version > 0),
    created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

INSERT INTO sys_sync_state (singleton, instance_id, protocol_version)
VALUES (1, randomblob(16), 1);

CREATE TABLE sys_sync_event (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id UUID NOT NULL UNIQUE,
    source_instance_id UUID NOT NULL REFERENCES sys_sync_state(instance_id),
    protocol_version INTEGER NOT NULL CHECK (protocol_version > 0),
    domain_id UUID NOT NULL REFERENCES sys_domain(sys_id),
    table_name TEXT NOT NULL REFERENCES sys_table(name),
    record_id UUID NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('create', 'update', 'delete')),
    base_revision INTEGER,
    revision INTEGER NOT NULL CHECK (revision >= 0),
    actor_id UUID REFERENCES sys_user(sys_id),
    record_data JSON CHECK (
        record_data IS NULL OR (json_valid(record_data) AND json_type(record_data) = 'object')
    ),
    created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK (
        (operation = 'create' AND base_revision IS NULL AND revision = 0 AND record_data IS NOT NULL)
        OR
        (operation = 'update' AND base_revision IS NOT NULL AND revision = base_revision + 1 AND record_data IS NOT NULL)
        OR
        (operation = 'delete' AND base_revision IS NOT NULL AND revision = base_revision + 1 AND record_data IS NULL)
    )
);

CREATE INDEX sys_sync_event_domain_sequence_idx
    ON sys_sync_event(domain_id, sequence);
CREATE INDEX sys_sync_event_record_idx
    ON sys_sync_event(source_instance_id, table_name, record_id, revision);

CREATE TRIGGER sys_sync_event_prevent_update
BEFORE UPDATE ON sys_sync_event
BEGIN
    SELECT RAISE(ABORT, 'sync events are immutable');
END;

CREATE TRIGGER sys_sync_event_prevent_delete
BEFORE DELETE ON sys_sync_event
BEGIN
    SELECT RAISE(ABORT, 'sync events are immutable');
END;
