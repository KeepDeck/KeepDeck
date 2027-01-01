-- A delivery batch either carries one publication or points to a public
-- round. Keep legacy publication and notice IDs stable across this upgrade.
CREATE TABLE notice_batches (
    id TEXT PRIMARY KEY,
    review TEXT NOT NULL,
    round INTEGER NOT NULL,
    author TEXT NOT NULL,
    request_key TEXT,
    publication TEXT UNIQUE REFERENCES publications(id) ON DELETE CASCADE,
    message TEXT,
    CHECK ((publication IS NULL AND request_key IS NOT NULL)
        OR (publication IS NOT NULL AND publication = id AND request_key IS NULL)),
    UNIQUE (author, request_key),
    FOREIGN KEY (review, round) REFERENCES rounds(review, number) ON DELETE CASCADE
) STRICT;
CREATE INDEX notice_batches_by_round ON notice_batches(review, round);

INSERT INTO notice_batches(id,review,round,author,publication)
SELECT id,review,round,author,id FROM publications
WHERE EXISTS (SELECT 1 FROM notices WHERE publication=publications.id);

ALTER TABLE notices RENAME TO old_notices;
CREATE TABLE notices (
    id TEXT PRIMARY KEY,
    publication TEXT NOT NULL REFERENCES notice_batches(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending','stopped','refused','delivered')),
    UNIQUE(publication, recipient)
) STRICT;
INSERT INTO notices(id,publication,recipient,status)
SELECT id,publication,recipient,status FROM old_notices ORDER BY rowid;
DROP TABLE old_notices;
CREATE INDEX notices_by_recipient ON notices(recipient,publication);
