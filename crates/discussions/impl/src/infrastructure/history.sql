-- Store the order in which messages became visible. A reply started earlier
-- can be published later. The cursor must survive VACUUM and restarts.
ALTER TABLE messages ADD COLUMN visible_at INTEGER;
UPDATE messages SET visible_at=(SELECT v.rowid FROM published_versions v WHERE v.message=messages.id);
CREATE UNIQUE INDEX review_position ON messages(review,visible_at) WHERE visible_at IS NOT NULL;
CREATE INDEX review_roots ON messages(review,is_reply,visible_at);
CREATE INDEX thread_history ON messages(review,thread,is_reply,visible_at);
