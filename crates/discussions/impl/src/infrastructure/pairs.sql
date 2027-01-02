-- The pair is a fixed-size key of the branch and base a public review
-- compares. Reviews recorded without their inputs share a key of their own,
-- and a review of anything else has one to itself. Null only until the first
-- write beside it, in the same transaction.
ALTER TABLE public_reviews ADD COLUMN pair BLOB;

-- Every change of a public review takes the next number of its workspace, and
-- leaves it on what it changed. A reader that comes back to a pair asks what
-- has a later one than it knew.
ALTER TABLE review_counters ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;

-- Totals over all reviews of a pair.
CREATE TABLE review_pairs (
    workspace TEXT NOT NULL,
    pair BLOB NOT NULL,
    source TEXT NOT NULL,
    open INTEGER NOT NULL CHECK (open>=0),
    revision INTEGER NOT NULL,
    PRIMARY KEY (workspace,pair)
) STRICT;

-- What a list of discussions shows, in the order it shows it, so a page is a
-- run of neighbours and not a search for each. rank is the review's number
-- below zero: the newest comes first. Those without an open thread, and closed
-- threads, lie apart: a page of open ones steps over none of them. Everything
-- here is taken from the other tables and changes in the same transaction.
CREATE TABLE discussion_reviews (
    workspace TEXT NOT NULL,
    pair BLOB NOT NULL,
    done INTEGER NOT NULL CHECK (done=(open=0)),
    rank INTEGER NOT NULL,
    review TEXT NOT NULL,
    round INTEGER NOT NULL,
    presentation TEXT NOT NULL,
    provenance TEXT,
    author TEXT NOT NULL,
    assignment_uuid TEXT,
    epoch TEXT,
    open INTEGER NOT NULL CHECK (open>=0),
    revision INTEGER NOT NULL,
    PRIMARY KEY (workspace,pair,done,rank)
) STRICT, WITHOUT ROWID;

CREATE TABLE discussion_threads (
    workspace TEXT NOT NULL,
    pair BLOB NOT NULL,
    closed INTEGER NOT NULL CHECK (closed=(closure IS NOT NULL)),
    rank INTEGER NOT NULL,
    at INTEGER NOT NULL,
    review TEXT NOT NULL,
    thread TEXT NOT NULL,
    author TEXT NOT NULL,
    round INTEGER NOT NULL,
    -- What it was started on, and its lines there. The quotation stays with
    -- the anchor.
    presentation TEXT NOT NULL,
    place TEXT,
    -- The last change of where it stands or of whether it is closed. A reply
    -- is neither.
    placed INTEGER NOT NULL,
    version INTEGER NOT NULL DEFAULT 0,
    closure TEXT CHECK (closure IN ('resolved','accepted')),
    -- The round whose code is said to answer it.
    ready INTEGER,
    replies INTEGER NOT NULL DEFAULT 0,
    last_reply INTEGER NOT NULL DEFAULT 0,
    -- Where the comment begins. The comment itself is never read for a list.
    preview TEXT NOT NULL,
    cut INTEGER NOT NULL CHECK (cut IN (0,1)),
    PRIMARY KEY (workspace,pair,closed,rank,at)
) STRICT, WITHOUT ROWID;
CREATE INDEX discussion_places ON discussion_threads(workspace,pair,placed,rank,at)
    WHERE place IS NOT NULL;

-- A review that compares another pair since this change. Its threads are
-- there, and nothing else here tells of them.
CREATE TABLE discussion_departures (
    workspace TEXT NOT NULL,
    pair BLOB NOT NULL,
    revision INTEGER NOT NULL,
    rank INTEGER NOT NULL,
    PRIMARY KEY (workspace,pair,revision)
) STRICT, WITHOUT ROWID;
