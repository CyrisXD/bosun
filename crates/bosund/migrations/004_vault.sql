-- A note about a vault entry that is safe to show (never part of the secret).
ALTER TABLE vault_entries ADD COLUMN detail TEXT NOT NULL DEFAULT '';
