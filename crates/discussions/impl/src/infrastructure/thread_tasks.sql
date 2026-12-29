-- Board keys and task titles can change. Keep only the stable identity.
CREATE TABLE thread_tasks (
    review TEXT NOT NULL REFERENCES public_reviews(review) ON DELETE CASCADE,
    thread TEXT NOT NULL,
    task_uid TEXT NOT NULL,
    PRIMARY KEY (review, thread, task_uid)
) STRICT;
