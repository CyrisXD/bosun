-- Clear chat: archived messages stay (hidden from the chat) and are searchable.
ALTER TABLE messages ADD COLUMN archived_at INTEGER;
-- The memory a harness session was started with (its system prompt keeps it, for the prompt
-- cache) and the memory the bot was last told about. JSON: {"bot": "...", "group": "..."}.
ALTER TABLE sessions ADD COLUMN memory_seen TEXT;
ALTER TABLE sessions ADD COLUMN memory_told TEXT;
-- Versions of a bot's or group's main memory the bot cannot touch. owner: "bot:<id>" or "group:<chat id>".
CREATE TABLE memory_versions (
  id INTEGER PRIMARY KEY AUTOINCREMENT, owner TEXT NOT NULL, at INTEGER NOT NULL,
  source TEXT NOT NULL, text TEXT NOT NULL
);
CREATE INDEX memory_versions_owner ON memory_versions (owner, id);
-- Archived messages for `chat_search`.
CREATE VIRTUAL TABLE archive_fts USING fts5(
  text, who UNINDEXED, message_id UNINDEXED, chat_id UNINDEXED, at UNINDEXED,
  tokenize = 'porter unicode61'
);
