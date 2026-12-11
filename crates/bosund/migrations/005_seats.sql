-- A bot's seat on a computer: which display is its own. `container` already names the computer.
ALTER TABLE sandboxes ADD COLUMN display INTEGER NOT NULL DEFAULT 1;
