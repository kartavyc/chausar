-- Forgetting a person is the one change a consent record allows. Who it was, their words and where
-- they said them go together; what was decided, about what and when never changes. An address is
-- only ever cleared with the words, so a refusal cannot quietly stop counting.
DROP TRIGGER consent_unchanged;
CREATE TRIGGER consent_unchanged BEFORE UPDATE ON consent_records WHEN NOT (
  NEW.seq IS OLD.seq AND NEW.id IS OLD.id AND NEW.workspace_id IS OLD.workspace_id AND NEW.purpose IS OLD.purpose
  AND NEW.channel IS OLD.channel AND NEW.granted IS OLD.granted AND NEW.given_by IS OLD.given_by AND NEW.version IS OLD.version
  AND NEW.at IS OLD.at AND NEW.valid_until IS OLD.valid_until AND NEW.recorded_by IS OLD.recorded_by AND NEW.recorded_at IS OLD.recorded_at
  AND ((NEW.address IS OLD.address AND NEW.exact_key IS OLD.exact_key AND NEW.match_key IS OLD.match_key)
    OR (NEW.address IS NULL AND NEW.exact_key IS NULL AND NEW.match_key IS NULL AND NEW.text='[forgotten]' AND NEW.source='[forgotten]'))
  AND ((NEW.about_type IS OLD.about_type AND NEW.about_id IS OLD.about_id) OR (NEW.about_type IS NULL AND NEW.about_id IS NULL))
  AND (NEW.text IS OLD.text OR instr(NEW.text, '[forgotten]') > 0)
  AND (NEW.source IS OLD.source OR instr(NEW.source, '[forgotten]') > 0)
) BEGIN SELECT RAISE(ABORT, 'consent records are never changed'); END;
