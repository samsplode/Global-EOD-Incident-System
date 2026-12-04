CREATE TABLE sys_mutation_idempotency (
    domain_id UUID NOT NULL REFERENCES sys_domain(sys_id),
    user_id UUID NOT NULL REFERENCES sys_user(sys_id),
    table_name TEXT NOT NULL REFERENCES sys_table(name),
    record_id UUID NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('update', 'delete')),
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    result_status INTEGER NOT NULL,
    result_record JSON,
    created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (domain_id, user_id, table_name, record_id, operation, idempotency_key),
    CHECK (length(idempotency_key) BETWEEN 1 AND 128)
);
