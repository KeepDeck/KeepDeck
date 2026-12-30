CREATE TABLE profile (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    uuid TEXT NOT NULL
) STRICT;

CREATE TABLE reviews (
    uid TEXT PRIMARY KEY,
    workspace TEXT NOT NULL,
    source TEXT NOT NULL
) STRICT;
CREATE INDEX reviews_by_workspace ON reviews(workspace, source);

CREATE TABLE rounds (
    review TEXT NOT NULL REFERENCES reviews(uid) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number > 0),
    presentation TEXT NOT NULL,
    PRIMARY KEY (review, number)
) STRICT;

CREATE TABLE messages (
    id TEXT PRIMARY KEY,
    review TEXT NOT NULL,
    round INTEGER NOT NULL,
    thread TEXT NOT NULL,
    author TEXT NOT NULL,
    FOREIGN KEY (review, round) REFERENCES rounds(review, number) ON DELETE CASCADE
) STRICT;
CREATE INDEX messages_by_review ON messages(review, round, author);

-- A revision is its own receipt. BEGIN IMMEDIATE serializes the lookup and
-- insert for a request key scoped to one author and one presentation.
CREATE TABLE revisions (
    message TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    version INTEGER NOT NULL CHECK (version > 0),
    body TEXT NOT NULL,
    request_key TEXT NOT NULL,
    opened_review INTEGER NOT NULL CHECK (opened_review IN (0, 1)),
    PRIMARY KEY (message, version)
) STRICT;
CREATE INDEX revisions_by_key ON revisions(request_key);

CREATE VIEW drafts AS
    SELECT r.workspace, r.source, p.presentation, m.author,
           m.review, m.id AS message, m.thread, m.round,
           v.version, v.body, v.request_key, v.opened_review
      FROM reviews r
      JOIN rounds p ON p.review = r.uid
      JOIN messages m ON m.review = p.review AND m.round = p.number
      JOIN revisions v ON v.message = m.id;

PRAGMA user_version = 1;
