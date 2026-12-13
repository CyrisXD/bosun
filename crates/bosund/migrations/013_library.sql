-- One library of skills, MCP servers and local tools; bots are given items by id.
-- A skill's text lives in <home>/library/skills/<name>/ (or a repo's .bosun/skills for a project
-- skill, id proj_…); an MCP server's setup is `config` (McpServer JSON, secrets as vault ids).
CREATE TABLE library_items (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  -- "all" (new bots too), "some" (library_bots) or "none".
  assign TEXT NOT NULL DEFAULT 'none',
  config TEXT,
  -- An MCP server's tool schemas, measured on its last test.
  tokens INTEGER NOT NULL DEFAULT 0,
  health TEXT NOT NULL DEFAULT '',
  health_note TEXT NOT NULL DEFAULT '',
  checked_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE library_bots (
  item_id TEXT NOT NULL REFERENCES library_items(id) ON DELETE CASCADE,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  PRIMARY KEY (item_id, bot_id)
);
CREATE INDEX library_bots_bot ON library_bots (bot_id);
