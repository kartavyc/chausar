-- An empty selection preserves the existing all-media policy and any other rules.
ALTER TABLE content_paid_limits ADD COLUMN ask_kinds TEXT NOT NULL DEFAULT '[]'
    CHECK(json_valid(ask_kinds) AND json_type(ask_kinds) = 'array');
