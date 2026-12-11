-- Workers: an agent in its own git worktree, started by a project bot.
CREATE TABLE workers (
  id TEXT PRIMARY KEY,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  project_id TEXT NOT NULL,
  name TEXT NOT NULL,
  branch TEXT NOT NULL,
  worktree TEXT NOT NULL,
  repo TEXT NOT NULL,
  harness TEXT NOT NULL,
  mode TEXT NOT NULL DEFAULT 'interactive',
  status TEXT NOT NULL,
  status_line TEXT NOT NULL DEFAULT '',
  summary TEXT NOT NULL DEFAULT '',
  term_id TEXT,
  pr_url TEXT,
  pr_state TEXT NOT NULL DEFAULT '',
  chat_id TEXT NOT NULL,
  message_id TEXT NOT NULL,
  hook_token TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  finished_at INTEGER
);
CREATE INDEX workers_bot ON workers (bot_id);
CREATE UNIQUE INDEX workers_hook ON workers (hook_token);
