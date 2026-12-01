-- The database is the source of every board from the moment it is made:
-- the move from the old board files is gone. A move cut short left the
-- boards its import staged, never verified and so never activated; without
-- this step they would become live boards. They are thrown away, as the
-- next move would have thrown them away. No write could land on them,
-- since every write needed the move's activation, and the files they came
-- from stay where they are. Then the move's record goes, and its table
-- with it: nothing else ever wrote there.
DELETE FROM task_log WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM task_comments WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM task_artifacts WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM task_labels WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM task_briefs WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM task_keys WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM tasks WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM relations WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM requests WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM search WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM fts_docs WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DELETE FROM boards WHERE EXISTS (SELECT 1 FROM meta WHERE key = 'migration' AND value = 'pending');
DROP TABLE meta;
