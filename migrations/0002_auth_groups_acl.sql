INSERT INTO sys_role (name, description) VALUES
    ('platform_admin', 'Full administrative access to the platform'),
    ('incident_agent', 'Create and manage task and incident records'),
    ('knowledge_manager', 'Manage knowledge articles'),
    ('data_importer', 'Import records into approved tables');

INSERT INTO sys_group (domain_id, name, description)
SELECT sys_id, 'service_desk', 'Service desk agents'
FROM sys_domain WHERE name = 'default';

INSERT INTO sys_group (domain_id, name, description)
SELECT sys_id, 'data_stewards', 'Users approved to import and maintain data'
FROM sys_domain WHERE name = 'default';

INSERT INTO sys_group_has_role (group_id, role_id)
SELECT g.sys_id, r.sys_id
FROM sys_group g
JOIN sys_domain d ON d.sys_id = g.domain_id AND d.name = 'default'
JOIN sys_role r ON r.name = 'incident_agent'
WHERE g.name = 'service_desk';

INSERT INTO sys_group_has_role (group_id, role_id)
SELECT g.sys_id, r.sys_id
FROM sys_group g
JOIN sys_domain d ON d.sys_id = g.domain_id AND d.name = 'default'
JOIN sys_role r ON r.name = 'data_importer'
WHERE g.name = 'data_stewards';

UPDATE sys_field SET choice_list = 'task_state'
WHERE table_name = 'task' AND name = 'state';

UPDATE sys_field SET choice_list = 'change_risk'
WHERE table_name = 'change_request' AND name = 'risk';

UPDATE sys_field SET choice_list = 'ci_operational_status'
WHERE table_name = 'cmdb_ci' AND name = 'operational_status';

WITH choices(table_name, field_name, value, label, ordinal) AS (
    VALUES
        ('task', 'state', 'new', 'New', 10),
        ('task', 'state', 'in_progress', 'In Progress', 20),
        ('task', 'state', 'on_hold', 'On Hold', 30),
        ('task', 'state', 'resolved', 'Resolved', 40),
        ('task', 'state', 'closed', 'Closed', 50),
        ('change_request', 'risk', 'low', 'Low', 10),
        ('change_request', 'risk', 'moderate', 'Moderate', 20),
        ('change_request', 'risk', 'high', 'High', 30),
        ('cmdb_ci', 'operational_status', 'installed', 'Installed', 10),
        ('cmdb_ci', 'operational_status', 'operational', 'Operational', 20),
        ('cmdb_ci', 'operational_status', 'retired', 'Retired', 30)
)
INSERT INTO sys_choice (field_id, value, label, ordinal)
SELECT f.sys_id, c.value, c.label, c.ordinal
FROM sys_field f
JOIN choices c ON f.table_name = c.table_name AND f.name = c.field_name;

WITH table_operations(table_name, operation) AS (
    VALUES
        ('task', 'create'), ('task', 'read'), ('task', 'update'), ('task', 'delete'),
        ('incident', 'create'), ('incident', 'read'), ('incident', 'update'), ('incident', 'delete'),
        ('problem', 'create'), ('problem', 'read'), ('problem', 'update'), ('problem', 'delete'),
        ('change_request', 'create'), ('change_request', 'read'), ('change_request', 'update'), ('change_request', 'delete')
)
INSERT INTO sys_acl (table_name, operation, role_id, effect)
SELECT t.table_name, t.operation, r.sys_id, 'allow'
FROM table_operations t
JOIN sys_role r ON r.name = 'incident_agent';

WITH tables(table_name) AS (
    VALUES
        ('task'), ('incident'), ('problem'), ('change_request'),
        ('cmdb_ci'), ('cmdb_rel_ci'), ('knowledge'), ('alert')
)
INSERT INTO sys_acl (table_name, operation, role_id, effect)
SELECT t.table_name, 'create', r.sys_id, 'allow'
FROM tables t
JOIN sys_role r ON r.name = 'data_importer';

INSERT INTO sys_acl (table_name, operation, group_id, effect)
SELECT 'cmdb_ci', 'read', g.sys_id, 'allow'
FROM sys_group g
JOIN sys_domain d ON d.sys_id = g.domain_id AND d.name = 'default'
WHERE g.name = 'data_stewards';
