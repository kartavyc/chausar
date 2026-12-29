-- Existing limits were explicitly for automated runs only. Opt in separately.
ALTER TABLE content_paid_limits ADD COLUMN open_limit INTEGER CHECK(open_limit >= 0);

-- A client retry names the same intent even after a crash or a completed job.
-- Previous orders have no such identity. Never infer one from a prompt.
ALTER TABLE content_generations ADD COLUMN order_key TEXT;
CREATE UNIQUE INDEX content_order_key ON content_generations(workspace_id, order_key)
    WHERE order_key IS NOT NULL;

-- Older direct orders did not record their units. Leave paid_run NULL for them.
UPDATE content_generations
SET paid_units = CASE WHEN json_valid(input) AND json_type(input, '$.count') = 'integer'
                      THEN max(1, json_extract(input, '$.count')) ELSE 1 END
WHERE paid_units = 0 AND kind IN ('image','video') AND json_valid(quote) AND json_extract(quote, '$.paid');

CREATE INDEX content_open_orders ON content_generations(workspace_id, state)
    WHERE state IN ('queued','dispatching','stopping','submitted','paused','uncertain');
