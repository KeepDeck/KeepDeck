-- The rank at a reader's high-water mark is the number of published replies
-- it can see. Drafts and discarded receipts never get a rank.
ALTER TABLE messages ADD COLUMN reply_number INTEGER CHECK(reply_number > 0);
-- Visit published roots as their own partitions to match the index order.
-- With an is_reply filter in the window, SQLite sorts each thread again.
UPDATE messages
   SET reply_number=numbered.number
  FROM (
    SELECT rowid AS id, CASE WHEN is_reply=1 THEN row_number() OVER (
      PARTITION BY review,thread,is_reply ORDER BY visible_at
    ) END AS number
    FROM messages INDEXED BY thread_history
    WHERE visible_at IS NOT NULL
  ) AS numbered
 WHERE messages.rowid=numbered.id AND numbered.number IS NOT NULL;

-- Seek straight to a page even when other threads in the review are busy.
CREATE INDEX thread_positions ON messages(review,thread,visible_at)
    WHERE visible_at IS NOT NULL;
