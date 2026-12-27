-- Existing assignments start at version zero. A role's team at the time
-- of an earlier action cannot be inferred from the current assignment.
ALTER TABLE tasks ADD COLUMN assignment_v BIGINT NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN author_team_id TEXT;
ALTER TABLE task_comments ADD COLUMN author_team_id TEXT;
ALTER TABLE task_log ADD COLUMN author_team_id TEXT;
ALTER TABLE task_log ADD COLUMN author_kind TEXT;
ALTER TABLE relations ADD COLUMN by_team_id TEXT;
