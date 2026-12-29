-- Schema 2. A Git round already has the comparison digest in presentation.
-- Set its source when the first verified selection arrives on that round.
ALTER TABLE rounds ADD COLUMN git_source TEXT;

CREATE TABLE anchors (
    review TEXT NOT NULL,
    thread TEXT NOT NULL,
    original_round INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (review, thread),
    FOREIGN KEY (review, original_round) REFERENCES rounds(review, number) ON DELETE CASCADE
) STRICT;

CREATE VIEW anchored_drafts AS
    SELECT d.*, p.git_source, a.payload
      FROM drafts d
      JOIN rounds p ON p.review = d.review AND p.number = d.round
      LEFT JOIN anchors a ON a.review = d.review AND a.thread = d.thread;

PRAGMA user_version = 2;
