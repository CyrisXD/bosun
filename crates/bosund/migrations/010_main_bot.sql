-- One main bot a host: the bot that manages Bosun itself for the owner.
CREATE UNIQUE INDEX IF NOT EXISTS bots_one_main ON bots(kind) WHERE kind = 'main';
