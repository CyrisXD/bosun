-- Per-bot allow and block lists for agent tools. They grow from approval cards.
CREATE TABLE approval_rules (
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  tool TEXT NOT NULL,
  rule TEXT NOT NULL, -- 'allow' or 'block'
  created_at INTEGER NOT NULL,
  PRIMARY KEY (bot_id, tool)
);
