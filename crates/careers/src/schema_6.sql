CREATE TABLE careers_approach_questions(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL REFERENCES careers_candidates(id),
  sequence_id TEXT NOT NULL REFERENCES careers_outreach(sequence_id), step INTEGER, fingerprint TEXT NOT NULL,
  versions TEXT NOT NULL, language TEXT NOT NULL, direct INTEGER NOT NULL, content TEXT NOT NULL,
  asked_at INTEGER NOT NULL, answer_statement TEXT REFERENCES careers_statements(id), answer_ref TEXT,
  UNIQUE(workspace_id, answer_ref)
) STRICT;
CREATE INDEX careers_approach_questions_sequence ON careers_approach_questions(workspace_id, sequence_id, step);
