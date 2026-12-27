-- Internal pointers only. They travel with neither workspace exports nor public links.
ALTER TABLE direct_messages ADD COLUMN target TEXT;
