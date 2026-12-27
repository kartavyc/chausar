-- The agent's run that is writing it, and what that run is waiting for, in words.
ALTER TABLE workflow_drafts ADD COLUMN agent_run TEXT;
ALTER TABLE workflow_drafts ADD COLUMN waiting TEXT;
