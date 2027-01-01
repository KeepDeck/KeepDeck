-- Keep request receipts and positions after discarding their private content.
ALTER TABLE messages ADD COLUMN discarded INTEGER NOT NULL DEFAULT 0 CHECK(discarded IN (0,1));

DROP INDEX private_positions;
CREATE INDEX private_positions ON messages(author,draft_scope,draft_position,review,round,id)
    WHERE visible_at IS NULL AND discarded=0;
CREATE INDEX private_review_positions ON messages(author,review,draft_position,round,id)
    WHERE visible_at IS NULL AND discarded=0;

DROP VIEW anchored_drafts;
CREATE VIEW anchored_drafts AS
    SELECT d.*, p.git_source, a.payload, p.presentation AS original_presentation, m.is_reply, m.discarded
      FROM drafts d
      JOIN messages m ON m.id=d.message
      LEFT JOIN anchors a ON a.review=d.review AND a.thread=d.thread
      JOIN rounds p ON p.review=d.review AND p.number=coalesce(a.original_round,d.round);
