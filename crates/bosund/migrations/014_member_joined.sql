-- When a bot joined a group: `chat_search` only finds what was said from then on.
-- Members from before this column keep 0 (they see the whole archive, as they did).
ALTER TABLE chat_members ADD COLUMN joined_at INTEGER NOT NULL DEFAULT 0;
