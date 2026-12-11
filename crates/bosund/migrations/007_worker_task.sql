-- M14: what a worker was asked to do, in the owner's or the manager's words.
ALTER TABLE workers ADD COLUMN task TEXT NOT NULL DEFAULT '';
