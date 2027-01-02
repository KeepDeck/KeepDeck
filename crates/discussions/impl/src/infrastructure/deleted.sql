-- A published message marked as discarded is a comment that its author
-- deleted: the text is gone, its place and number stay. Older versions never
-- marked a published one, so there is nothing to count here.
--
-- How many replies of a thread are deleted, by blocks of their numbers: one
-- number at level 0, and sixteen times more at each level above. Any count up
-- to a number adds at most fifteen blocks of each of the eight levels.
CREATE TABLE deleted_replies (
    review TEXT NOT NULL REFERENCES public_reviews(review) ON DELETE CASCADE,
    thread TEXT NOT NULL,
    level INTEGER NOT NULL CHECK (level BETWEEN 0 AND 7),
    block INTEGER NOT NULL CHECK (block>=0),
    count INTEGER NOT NULL CHECK (count>0),
    PRIMARY KEY (review,thread,level,block)
) STRICT, WITHOUT ROWID;
