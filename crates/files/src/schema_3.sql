-- How far a terminal's commands can reach: none (as the person), confined, or widened.
ALTER TABLE terminals ADD COLUMN confinement TEXT NOT NULL DEFAULT 'none';
