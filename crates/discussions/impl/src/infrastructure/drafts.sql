-- An author's cursor survives publication of the boundary, VACUUM and
-- restarts. Only the private index is walked when reading another page.
ALTER TABLE messages ADD COLUMN draft_position INTEGER;
WITH positions AS MATERIALIZED (
    SELECT id, row_number() OVER (PARTITION BY author ORDER BY rowid) AS pos
    FROM messages WHERE visible_at IS NULL
)
UPDATE messages SET draft_position=(SELECT pos FROM positions WHERE positions.id=messages.id)
WHERE visible_at IS NULL;
CREATE UNIQUE INDEX author_position ON messages(author,draft_position);
CREATE INDEX private_positions ON messages(author,draft_position,review,round,id)
    WHERE visible_at IS NULL;
