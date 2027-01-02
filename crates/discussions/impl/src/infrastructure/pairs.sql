-- Each public review keeps its pair, a fixed-size key of the branch and base
-- it compares, and how many of its threads are not closed. Reviews recorded
-- without their inputs share a key of their own. Null is a review of anything
-- else.
ALTER TABLE public_reviews ADD COLUMN pair BLOB;
ALTER TABLE public_reviews ADD COLUMN open INTEGER NOT NULL DEFAULT 0 CHECK (open>=0);
ALTER TABLE public_reviews ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
-- On a root only: its last decision closed the thread.
ALTER TABLE messages ADD COLUMN closed INTEGER NOT NULL DEFAULT 0 CHECK (closed IN (0,1));

-- The same totals over all reviews of a pair.
CREATE TABLE review_pairs (
    workspace TEXT NOT NULL,
    pair BLOB NOT NULL,
    source TEXT NOT NULL,
    open INTEGER NOT NULL CHECK (open>=0),
    revision INTEGER NOT NULL,
    PRIMARY KEY (workspace,pair)
) STRICT;

CREATE UNIQUE INDEX reviews_by_pair ON public_reviews(workspace,pair,number) WHERE pair IS NOT NULL;
-- With these a page of open threads steps over no closed review or thread.
CREATE UNIQUE INDEX open_reviews_by_pair ON public_reviews(workspace,pair,number) WHERE open>0;
CREATE INDEX open_roots ON messages(review,visible_at)
    WHERE is_reply=0 AND closed=0 AND visible_at IS NOT NULL;
