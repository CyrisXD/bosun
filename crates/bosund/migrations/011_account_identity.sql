-- Who is signed in to an account Bosun signed in, and on what plan.
ALTER TABLE accounts ADD COLUMN email TEXT NOT NULL DEFAULT '';
ALTER TABLE accounts ADD COLUMN plan TEXT NOT NULL DEFAULT '';
-- The same person is added once per agent.
CREATE UNIQUE INDEX accounts_email ON accounts (harness, lower(email)) WHERE email != '';
