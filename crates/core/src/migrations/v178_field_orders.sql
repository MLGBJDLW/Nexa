CREATE TABLE field_orders (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    device TEXT NOT NULL,
    packet TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX field_orders_device ON field_orders(device, created_at);
CREATE INDEX field_orders_source ON field_orders(source, created_at);
CREATE TABLE field_answers (
    order_id TEXT NOT NULL REFERENCES field_orders(id) ON DELETE CASCADE,
    business_key TEXT NOT NULL,
    answer TEXT NOT NULL,
    photo TEXT,
    unresolved INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(order_id, business_key)
);
