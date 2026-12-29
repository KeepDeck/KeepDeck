-- Every pre-v6 message started a thread. Published replies reuse the root's
-- original selection, even if they were written against a later round.
ALTER TABLE messages ADD COLUMN is_reply INTEGER NOT NULL DEFAULT 0 CHECK(is_reply IN (0,1));
CREATE UNIQUE INDEX thread_root ON messages(review,thread) WHERE is_reply=0;

CREATE TABLE presentations (
    review TEXT NOT NULL,
    round INTEGER NOT NULL,
    author TEXT NOT NULL,
    request_key TEXT NOT NULL,
    PRIMARY KEY (review,round),
    UNIQUE (author,request_key),
    FOREIGN KEY (review,round) REFERENCES rounds(review,number) ON DELETE CASCADE
) STRICT;

DROP VIEW anchored_drafts;
CREATE VIEW anchored_drafts AS
    SELECT d.*, p.git_source, a.payload, p.presentation AS original_presentation, m.is_reply
      FROM drafts d
      JOIN messages m ON m.id=d.message
      LEFT JOIN anchors a ON a.review=d.review AND a.thread=d.thread
      JOIN rounds p ON p.review=d.review AND p.number=coalesce(a.original_round,d.round);
