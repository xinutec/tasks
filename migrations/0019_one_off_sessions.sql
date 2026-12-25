-- Rows left by conversations that only ever read a digest. Every one-shot
-- `claude -p` on the Mac runs the prompt hook once, and each was recorded as a
-- session: nearly every row of the table. `sessions::seen` no longer records a
-- nameless reader; these are the rows already written.
--
-- A row with a name, a task, a line of history or a focus is kept.
DELETE FROM sessions
WHERE name IS NULL
  AND focus_until IS NULL
  AND id NOT IN (SELECT assignee_session FROM tasks WHERE assignee_session IS NOT NULL)
  AND id NOT IN (
      SELECT actor_id FROM task_events WHERE actor_kind = 'session' AND actor_id IS NOT NULL
  )
  AND id NOT IN (SELECT session FROM session_focus);
