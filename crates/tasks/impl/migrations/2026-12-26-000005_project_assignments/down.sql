ALTER TABLE relations DROP COLUMN by_team_id;
ALTER TABLE task_log DROP COLUMN author_kind;
ALTER TABLE task_log DROP COLUMN author_team_id;
ALTER TABLE task_comments DROP COLUMN author_team_id;
ALTER TABLE tasks DROP COLUMN author_team_id;
ALTER TABLE tasks DROP COLUMN assignment_v;
