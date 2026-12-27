-- A person's confirmation covers one move: from the clients the engine remembered the record
-- holding (`from_owners`) to the clients it holds now (`owners`), of one type of record
-- (`owner_type`). Rows from before have neither and cover nothing; records that existed then belong
-- to whom they belonged when this version started (business notes them at start).
ALTER TABLE record_confirmations ADD COLUMN from_owners TEXT;
ALTER TABLE record_confirmations ADD COLUMN owners TEXT;
ALTER TABLE record_confirmations ADD COLUMN owner_type TEXT;
