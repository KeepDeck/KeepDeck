CREATE TABLE decisions (
    review TEXT NOT NULL,
    thread TEXT NOT NULL,
    round INTEGER NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    author TEXT NOT NULL,
    request_key TEXT NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('ready','accept','return','reopen')),
    explanation TEXT,
    CHECK ((action='return')=(explanation IS NOT NULL)),
    PRIMARY KEY (review,thread,version),
    UNIQUE (author,request_key),
    FOREIGN KEY (review,round) REFERENCES rounds(review,number) ON DELETE CASCADE
) STRICT;
