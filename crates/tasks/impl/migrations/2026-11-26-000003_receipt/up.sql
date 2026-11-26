-- A board's receipt: the id of the latest request applied to it, written in
-- the same transaction as the change. A write whose answer was lost, and
-- whose id the request table has since let go of, meets the board's rev and
-- a conflict, which does not say whether that write landed; the receipt
-- does. NULL for a board no request has written since this step.
ALTER TABLE boards ADD COLUMN receipt TEXT;
