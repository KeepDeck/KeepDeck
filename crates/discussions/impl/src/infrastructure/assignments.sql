-- Keep the epoch on revocation. A later assignment of the same pane is a new grant.
CREATE TABLE review_assignments (
    review TEXT PRIMARY KEY REFERENCES public_reviews(review) ON DELETE CASCADE,
    assignment_uuid TEXT,
    epoch TEXT NOT NULL UNIQUE
) STRICT;
