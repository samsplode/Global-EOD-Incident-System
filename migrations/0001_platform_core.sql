CREATE TABLE sys_domain (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    name TEXT NOT NULL UNIQUE,
    parent_domain UUID REFERENCES sys_domain(sys_id),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE sys_table (
    name TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    plural_label TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    parent_table TEXT REFERENCES sys_table(name),
    is_extendable BOOLEAN NOT NULL DEFAULT TRUE,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT sys_table_name_format CHECK (
        length(name) BETWEEN 2 AND 63
        AND name GLOB '[a-z]*'
        AND name NOT GLOB '*[^a-z0-9_]*'
    )
);

CREATE TABLE sys_field (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    table_name TEXT NOT NULL REFERENCES sys_table(name) ON DELETE CASCADE,
    name TEXT NOT NULL,
    label TEXT NOT NULL,
    field_type TEXT NOT NULL CHECK (field_type IN (
        'string', 'integer', 'decimal', 'boolean', 'uuid', 'reference',
        'choice', 'datetime', 'date', 'json', 'journal'
    )),
    max_length INTEGER CHECK (max_length IS NULL OR max_length > 0),
    mandatory BOOLEAN NOT NULL DEFAULT FALSE,
    read_only BOOLEAN NOT NULL DEFAULT FALSE,
    default_value JSON,
    reference_table TEXT REFERENCES sys_table(name),
    choice_list TEXT,
    attributes JSON NOT NULL DEFAULT '{}',
    ordinal INTEGER NOT NULL DEFAULT 0,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (table_name, name),
    CONSTRAINT sys_field_name_format CHECK (
        length(name) BETWEEN 2 AND 63
        AND name GLOB '[a-z]*'
        AND name NOT GLOB '*[^a-z0-9_]*'
    ),
    CONSTRAINT sys_field_reference_type CHECK (
        (field_type = 'reference' AND reference_table IS NOT NULL)
        OR (field_type <> 'reference' AND reference_table IS NULL)
    )
);

CREATE TABLE sys_choice (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    field_id UUID NOT NULL REFERENCES sys_field(sys_id) ON DELETE CASCADE,
    value TEXT NOT NULL,
    label TEXT NOT NULL,
    ordinal INTEGER NOT NULL DEFAULT 0,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    UNIQUE (field_id, value)
);

CREATE TABLE sys_user (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    domain_id UUID NOT NULL REFERENCES sys_domain(sys_id),
    username TEXT NOT NULL,
    display_name TEXT NOT NULL,
    email TEXT,
    password_hash TEXT,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (domain_id, username),
    UNIQUE (sys_id, domain_id)
);

CREATE TABLE sys_role (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    name TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT ''
);

CREATE TABLE sys_user_has_role (
    user_id UUID NOT NULL REFERENCES sys_user(sys_id) ON DELETE CASCADE,
    role_id UUID NOT NULL REFERENCES sys_role(sys_id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, role_id)
);

CREATE TABLE sys_group (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    domain_id UUID NOT NULL REFERENCES sys_domain(sys_id),
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    active BOOLEAN NOT NULL DEFAULT TRUE,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (domain_id, name),
    UNIQUE (sys_id, domain_id)
);

CREATE TABLE sys_user_has_group (
    user_id UUID NOT NULL,
    group_id UUID NOT NULL,
    domain_id UUID NOT NULL,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (user_id, group_id),
    FOREIGN KEY (user_id, domain_id)
        REFERENCES sys_user(sys_id, domain_id) ON DELETE CASCADE,
    FOREIGN KEY (group_id, domain_id)
        REFERENCES sys_group(sys_id, domain_id) ON DELETE CASCADE
);
CREATE INDEX sys_user_has_group_group_idx ON sys_user_has_group(group_id);

CREATE TABLE sys_group_has_role (
    group_id UUID NOT NULL REFERENCES sys_group(sys_id) ON DELETE CASCADE,
    role_id UUID NOT NULL REFERENCES sys_role(sys_id) ON DELETE CASCADE,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (group_id, role_id)
);

CREATE TABLE sys_acl (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    table_name TEXT NOT NULL REFERENCES sys_table(name) ON DELETE CASCADE,
    field_name TEXT,
    operation TEXT NOT NULL CHECK (operation IN ('create', 'read', 'update', 'delete')),
    role_id UUID REFERENCES sys_role(sys_id) ON DELETE CASCADE,
    group_id UUID REFERENCES sys_group(sys_id) ON DELETE CASCADE,
    effect TEXT NOT NULL CHECK (effect IN ('allow', 'deny')),
    condition JSON NOT NULL DEFAULT '{}',
    active BOOLEAN NOT NULL DEFAULT TRUE,
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT sys_acl_exactly_one_subject CHECK (
        (role_id IS NOT NULL AND group_id IS NULL)
        OR (role_id IS NULL AND group_id IS NOT NULL)
    ),
    CONSTRAINT sys_acl_field_fk FOREIGN KEY (table_name, field_name)
        REFERENCES sys_field(table_name, name) ON DELETE CASCADE
);
CREATE INDEX sys_acl_lookup_idx ON sys_acl(table_name, operation, role_id) WHERE active;
CREATE INDEX sys_acl_group_lookup_idx
    ON sys_acl(table_name, operation, group_id) WHERE active AND group_id IS NOT NULL;

CREATE TABLE sys_record (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    table_name TEXT NOT NULL REFERENCES sys_table(name),
    domain_id UUID NOT NULL REFERENCES sys_domain(sys_id),
    data JSON NOT NULL DEFAULT '{}' CHECK (json_valid(data) AND json_type(data) = 'object'),
    sys_created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    sys_created_by UUID REFERENCES sys_user(sys_id),
    sys_updated_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    sys_updated_by UUID REFERENCES sys_user(sys_id),
    sys_mod_count INTEGER NOT NULL DEFAULT 0 CHECK (sys_mod_count >= 0)
);
CREATE INDEX sys_record_table_domain_idx ON sys_record(table_name, domain_id);
CREATE INDEX sys_record_created_idx ON sys_record(table_name, sys_created_on DESC);

CREATE TABLE sys_journal (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    record_id UUID NOT NULL REFERENCES sys_record(sys_id) ON DELETE CASCADE,
    field_name TEXT NOT NULL CHECK (field_name IN ('work_notes', 'comments')),
    value TEXT NOT NULL,
    created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    created_by UUID REFERENCES sys_user(sys_id)
);
CREATE INDEX sys_journal_record_idx ON sys_journal(record_id, created_on);

CREATE TABLE sys_audit (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    record_id UUID NOT NULL,
    table_name TEXT NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('insert', 'update', 'delete')),
    actor_id UUID REFERENCES sys_user(sys_id),
    changed_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    before_data JSON CHECK (before_data IS NULL OR json_valid(before_data)),
    after_data JSON CHECK (after_data IS NULL OR json_valid(after_data))
);
CREATE INDEX sys_audit_record_idx ON sys_audit(record_id, changed_on DESC);

CREATE TABLE sys_outbox (
    sys_id UUID PRIMARY KEY NOT NULL DEFAULT (randomblob(16)),
    event_type TEXT NOT NULL,
    aggregate_id UUID NOT NULL,
    payload JSON NOT NULL CHECK (json_valid(payload)),
    created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    published_on TEXT
);
CREATE INDEX sys_outbox_pending_idx ON sys_outbox(created_on) WHERE published_on IS NULL;

INSERT INTO sys_domain (name) VALUES ('default');

INSERT INTO sys_table (name, label, plural_label, description, parent_table) VALUES
    ('task', 'Task', 'Tasks', 'Common base record for work items', NULL),
    ('incident', 'Incident', 'Incidents', 'Unplanned interruption or reduction in service', 'task'),
    ('problem', 'Problem', 'Problems', 'Underlying cause of one or more incidents', 'task'),
    ('change_request', 'Change Request', 'Change Requests', 'Planned change to a service or configuration', 'task'),
    ('user', 'User', 'Users', 'Platform user identity', NULL),
    ('cmdb_ci', 'Configuration Item', 'Configuration Items', 'Managed configuration item', NULL),
    ('cmdb_rel_ci', 'CI Relationship', 'CI Relationships', 'Directed relationship between configuration items', NULL),
    ('knowledge', 'Knowledge Article', 'Knowledge Articles', 'Searchable knowledge content', NULL),
    ('alert', 'Alert', 'Alerts', 'Operational signal requiring evaluation', NULL);

INSERT INTO sys_field (
    table_name, name, label, field_type, mandatory, ordinal, reference_table
) VALUES
    ('task', 'number', 'Number', 'string', TRUE, 10, NULL),
    ('task', 'short_description', 'Short Description', 'string', TRUE, 20, NULL),
    ('task', 'description', 'Description', 'string', FALSE, 30, NULL),
    ('task', 'state', 'State', 'choice', TRUE, 40, NULL),
    ('task', 'priority', 'Priority', 'integer', FALSE, 50, NULL),
    ('task', 'assigned_to', 'Assigned To', 'reference', FALSE, 60, 'user'),
    ('incident', 'caller_id', 'Caller', 'reference', TRUE, 70, 'user'),
    ('incident', 'impact', 'Impact', 'integer', FALSE, 80, NULL),
    ('incident', 'urgency', 'Urgency', 'integer', FALSE, 90, NULL),
    ('problem', 'root_cause', 'Root Cause', 'string', FALSE, 100, NULL),
    ('change_request', 'risk', 'Risk', 'choice', FALSE, 110, NULL),
    ('change_request', 'planned_start', 'Planned Start', 'datetime', FALSE, 120, NULL),
    ('change_request', 'planned_end', 'Planned End', 'datetime', FALSE, 130, NULL),
    ('cmdb_ci', 'name', 'Name', 'string', TRUE, 10, NULL),
    ('cmdb_ci', 'ci_class', 'Class', 'string', TRUE, 20, NULL),
    ('cmdb_ci', 'operational_status', 'Operational Status', 'choice', FALSE, 30, NULL),
    ('cmdb_rel_ci', 'parent', 'Parent CI', 'reference', TRUE, 10, 'cmdb_ci'),
    ('cmdb_rel_ci', 'child', 'Child CI', 'reference', TRUE, 20, 'cmdb_ci'),
    ('cmdb_rel_ci', 'type', 'Relationship Type', 'string', TRUE, 30, NULL),
    ('knowledge', 'title', 'Title', 'string', TRUE, 10, NULL),
    ('knowledge', 'text', 'Text', 'string', TRUE, 20, NULL),
    ('alert', 'source', 'Source', 'string', TRUE, 10, NULL),
    ('alert', 'severity', 'Severity', 'integer', TRUE, 20, NULL);
