-- Schema 22. What belonged to a workspace belongs to a project: the same rows
-- under new names. SQLite carries a renamed column into the views and indexes
-- over it and moves no row. An index cannot be renamed without building it
-- anew, so reviews_by_workspace keeps its first name; no statement asks for it.
ALTER TABLE reviews RENAME COLUMN workspace TO project;
ALTER TABLE review_counters RENAME COLUMN workspace TO project;
ALTER TABLE public_reviews RENAME COLUMN workspace TO project;
ALTER TABLE review_inputs RENAME COLUMN workspace TO project;
ALTER TABLE review_pairs RENAME COLUMN workspace TO project;
ALTER TABLE discussion_reviews RENAME COLUMN workspace TO project;
ALTER TABLE discussion_threads RENAME COLUMN workspace TO project;
ALTER TABLE discussion_departures RENAME COLUMN workspace TO project;
