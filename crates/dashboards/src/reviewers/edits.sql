-- An optional, exact-version list binding on an existing local device grant.
-- Old grants remain read-only. Removing the reviewer also removes the binding.
ALTER TABLE dashboard_page_reviewers ADD COLUMN edit_binding TEXT;
