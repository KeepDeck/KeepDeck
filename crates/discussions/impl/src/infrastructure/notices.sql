-- Schema 4. Older publications had no addressed deliveries.
CREATE TABLE notices (
    id TEXT PRIMARY KEY,
    publication TEXT NOT NULL REFERENCES publications(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending','stopped','refused','delivered')),
    UNIQUE(publication, recipient)
) STRICT;
CREATE INDEX notices_by_recipient ON notices(recipient,publication);
PRAGMA user_version = 4;
