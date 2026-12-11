-- M11: settings a bot carries beyond its core fields (worker rules, extra tools, vault access),
-- as JSON, and an approval mode a routine's runs can use instead of the bot's.
ALTER TABLE bots ADD COLUMN settings TEXT NOT NULL DEFAULT '{}';
ALTER TABLE routines ADD COLUMN approval_mode TEXT;
