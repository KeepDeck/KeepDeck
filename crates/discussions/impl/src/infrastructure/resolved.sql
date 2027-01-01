-- An accept row closes a thread. Unchecked, it closed the thread without
-- judging a fix, and is read as that only. Every older row judged one. The
-- column is added in place: no row moves, and none is written.
ALTER TABLE decisions ADD COLUMN unchecked INTEGER NOT NULL DEFAULT 0
    CHECK (unchecked=0 OR (unchecked=1 AND action='accept'));
