CREATE TABLE review_inputs (
    workspace TEXT NOT NULL,
    source TEXT NOT NULL,
    author TEXT NOT NULL,
    id TEXT NOT NULL,
    snapshot TEXT NOT NULL,
    message TEXT,
    payload TEXT NOT NULL,
    PRIMARY KEY (workspace, source, author, id)
) STRICT;

CREATE INDEX review_inputs_by_message ON review_inputs(workspace, source, author, message);
