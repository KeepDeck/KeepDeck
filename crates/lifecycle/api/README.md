# keepdeck-lifecycle-api

What the lifecycle (`crates/lifecycle/impl`) offers other features, and
nothing else. Another feature depends on the lifecycle only through this
crate, never its `impl`.

Today it holds one model: `SessionId`, the id of a session the lifecycle
launched — what the terminal feature keys its table by.

It is pure: no IO, no clock, no threads, no rules. A test reads its source and
holds it to serde and ts-rs.
