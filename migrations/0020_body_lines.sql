-- How many lines `task show` prints of a body, counted when the body is
-- written. Counted at each read it was most of what a list cost: the trim is a
-- regular expression over the whole body.
--
-- SQL `TRIM()` removes only spaces, so a body of newlines would count as prose.
-- `[[:space:]]` and `CHAR(10)`, not `\s` and `\n`, which `NO_BACKSLASH_ESCAPES`
-- would break silently.
ALTER TABLE tasks
    ADD COLUMN body_lines INT UNSIGNED GENERATED ALWAYS AS (
        IF(
            body REGEXP '[^[:space:]]',
            LENGTH(REGEXP_REPLACE(body, '^[[:space:]]+|[[:space:]]+$', ''))
                - LENGTH(REPLACE(REGEXP_REPLACE(body, '^[[:space:]]+|[[:space:]]+$', ''), CHAR(10), ''))
                + 1,
            0
        )
    ) STORED;
