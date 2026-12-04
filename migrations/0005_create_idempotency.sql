CREATE TABLE sys_create_idempotency (
    domain_id UUID NOT NULL REFERENCES sys_domain(sys_id),
    user_id UUID NOT NULL REFERENCES sys_user(sys_id),
    table_name TEXT NOT NULL REFERENCES sys_table(name),
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    record_id UUID NOT NULL REFERENCES sys_record(sys_id),
    created_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (domain_id, user_id, table_name, idempotency_key),
    CHECK (length(idempotency_key) BETWEEN 1 AND 128)
);
