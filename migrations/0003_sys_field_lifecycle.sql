ALTER TABLE sys_field
    ADD COLUMN is_active BOOLEAN NOT NULL DEFAULT TRUE;

ALTER TABLE sys_field
    ADD COLUMN is_custom BOOLEAN NOT NULL DEFAULT FALSE;

ALTER TABLE sys_field
    ADD COLUMN is_protected BOOLEAN NOT NULL DEFAULT TRUE;

UPDATE sys_field
SET is_custom = TRUE,
    is_protected = FALSE
WHERE table_name NOT IN (
    'task',
    'incident',
    'problem',
    'change_request',
    'user',
    'cmdb_ci',
    'cmdb_rel_ci',
    'knowledge',
    'alert'
);

CREATE INDEX sys_field_active_table_ordinal_idx
    ON sys_field(table_name, is_active, ordinal);
