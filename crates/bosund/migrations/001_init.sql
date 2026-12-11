-- Bosun core data model. Times are milliseconds since the Unix epoch.
CREATE TABLE hosts (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, tag TEXT NOT NULL, url TEXT NOT NULL DEFAULT '',
  is_local INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL
);
CREATE TABLE projects (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL
);
CREATE TABLE accounts (
  id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, harness TEXT NOT NULL,
  config_dir TEXT NOT NULL DEFAULT '', fallback_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE chats (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE TABLE bots (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, colour TEXT NOT NULL,
  instructions TEXT NOT NULL DEFAULT '', harness TEXT NOT NULL, model TEXT, account TEXT,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  approval_mode TEXT NOT NULL DEFAULT 'ask', chat_id TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE TABLE chat_members (
  chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  position INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (chat_id, bot_id)
);
CREATE TABLE messages (
  id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL, role TEXT NOT NULL, bot_id TEXT, blocks TEXT NOT NULL,
  status TEXT NOT NULL, created_at INTEGER NOT NULL, UNIQUE (chat_id, seq)
);
-- Harness session to resume, per chat, bot, harness and account.
CREATE TABLE sessions (
  chat_id TEXT NOT NULL, bot_id TEXT NOT NULL, harness TEXT NOT NULL, account TEXT NOT NULL DEFAULT '',
  session_id TEXT NOT NULL, PRIMARY KEY (chat_id, bot_id, harness, account)
);
-- Questions, approvals and vault requests shown as cards in a chat.
CREATE TABLE cards (
  id TEXT PRIMARY KEY, chat_id TEXT NOT NULL, message_id TEXT NOT NULL, bot_id TEXT NOT NULL,
  kind TEXT NOT NULL, payload TEXT NOT NULL DEFAULT '{}', status TEXT NOT NULL DEFAULT 'pending',
  answer TEXT, created_at INTEGER NOT NULL, expires_at INTEGER
);
CREATE TABLE items (
  id TEXT PRIMARY KEY, bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', status TEXT NOT NULL,
  comments TEXT NOT NULL DEFAULT '[]', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE TABLE routines (
  id TEXT PRIMARY KEY, bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  name TEXT NOT NULL, prompt TEXT NOT NULL, triggers TEXT NOT NULL DEFAULT '[]',
  filters TEXT NOT NULL DEFAULT '[]', active INTEGER NOT NULL DEFAULT 1,
  timezone TEXT NOT NULL DEFAULT 'UTC', in_chat INTEGER NOT NULL DEFAULT 1,
  remember_items INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL DEFAULT '{}',
  next_run_at INTEGER, last_run_at INTEGER, created_at INTEGER NOT NULL
);
CREATE TABLE runs (
  id TEXT PRIMARY KEY, routine_id TEXT NOT NULL, bot_id TEXT NOT NULL, trigger TEXT NOT NULL,
  status TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '', test INTEGER NOT NULL DEFAULT 0,
  started_at INTEGER NOT NULL, finished_at INTEGER
);
-- `secret` is ciphertext (see the vault module). Values never leave the daemon.
CREATE TABLE vault_entries (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, origin TEXT NOT NULL DEFAULT '',
  username TEXT, secret BLOB NOT NULL, created_at INTEGER NOT NULL
);
CREATE TABLE sandboxes (
  id TEXT PRIMARY KEY, bot_id TEXT NOT NULL UNIQUE REFERENCES bots(id) ON DELETE CASCADE,
  provider TEXT NOT NULL, container TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'stopped',
  created_at INTEGER NOT NULL, last_used_at INTEGER
);
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE INDEX messages_chat_seq ON messages (chat_id, seq);
CREATE INDEX items_bot ON items (bot_id);
