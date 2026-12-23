-- One row, locked by whatever changes a link, a rank or a deadline.
--
-- The blocking rules span tasks: no loop, and nothing more urgent or due sooner
-- than what it waits for. Two writes to different tasks can each pass them and
-- together break them, and share no other row to wait on.
--
-- A row rather than `GET_LOCK`: a row lock ends with its transaction, where a
-- named lock stays with the pooled connection after an early return.
CREATE TABLE blocking_lock (
    id TINYINT UNSIGNED NOT NULL PRIMARY KEY
);

INSERT INTO blocking_lock (id) VALUES (1);
