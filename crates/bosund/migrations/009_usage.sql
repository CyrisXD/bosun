-- API-key accounts: the key itself stays in the vault.
ALTER TABLE accounts ADD COLUMN kind TEXT NOT NULL DEFAULT 'login';
ALTER TABLE accounts ADD COLUMN provider TEXT NOT NULL DEFAULT '';
ALTER TABLE accounts ADD COLUMN base_url TEXT NOT NULL DEFAULT '';
ALTER TABLE accounts ADD COLUMN vault_key TEXT NOT NULL DEFAULT '';
ALTER TABLE accounts ADD COLUMN model TEXT NOT NULL DEFAULT '';

-- One row per model call or turn.
CREATE TABLE usage (
    id TEXT PRIMARY KEY,
    at INTEGER NOT NULL,
    bot_id TEXT NOT NULL DEFAULT '',
    project_id TEXT NOT NULL DEFAULT '',
    chat_id TEXT NOT NULL DEFAULT '',
    message_id TEXT NOT NULL DEFAULT '',
    worker_id TEXT NOT NULL DEFAULT '',
    run_id TEXT NOT NULL DEFAULT '',
    harness TEXT NOT NULL DEFAULT '',
    provider TEXT NOT NULL DEFAULT '',
    account TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER NOT NULL DEFAULT 0,
    cache_write_tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    source TEXT NOT NULL,
    request_id TEXT NOT NULL DEFAULT '',
    what TEXT NOT NULL DEFAULT '',
    quantity REAL,
    unit TEXT NOT NULL DEFAULT ''
);
CREATE INDEX usage_at ON usage (at);
CREATE INDEX usage_bot ON usage (bot_id, at);
CREATE INDEX usage_project ON usage (project_id, at);
CREATE INDEX usage_message ON usage (message_id);

CREATE TABLE budgets (
    scope TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    daily_usd REAL,
    monthly_usd REAL,
    PRIMARY KEY (scope, scope_id)
);
