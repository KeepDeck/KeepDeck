-- Only the high-water mark survives deletion. Reusing an old number after
-- cleanup would silently retarget a reference to an unrelated review.
CREATE TABLE review_counters (
    workspace TEXT PRIMARY KEY,
    last INTEGER NOT NULL CHECK (last > 0)
) STRICT;

CREATE TABLE public_reviews (
    review TEXT PRIMARY KEY REFERENCES reviews(uid) ON DELETE CASCADE,
    workspace TEXT NOT NULL,
    number INTEGER NOT NULL CHECK (number > 0),
    UNIQUE (workspace, number)
) STRICT;

CREATE TABLE publications (
    id TEXT PRIMARY KEY,
    review TEXT NOT NULL,
    round INTEGER NOT NULL,
    author TEXT NOT NULL,
    request_key TEXT NOT NULL,
    UNIQUE (author, request_key),
    FOREIGN KEY (review, round) REFERENCES rounds(review, number) ON DELETE CASCADE
) STRICT;
CREATE INDEX publications_by_round ON publications(review, round);

-- Each message leaves the draft list exactly once. Earlier revisions remain
-- private. A replay reads the immutable selection from the same rows.
CREATE TABLE published_versions (
    publication TEXT NOT NULL REFERENCES publications(id) ON DELETE CASCADE,
    message TEXT PRIMARY KEY,
    version INTEGER NOT NULL,
    FOREIGN KEY (message, version) REFERENCES revisions(message, version) ON DELETE CASCADE
) STRICT;
CREATE INDEX published_by_batch ON published_versions(publication, message);

PRAGMA user_version = 3;
