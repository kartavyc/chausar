---
name: reversible-contact-cleanup
description: Explain CRM cleanup proof and help the owner prepare a reversible staged handoff from aggregate counts.
---

Check that rows before equal rows delivered plus approved retirements. An open group means some rows share a key and still need review. It is possible to have open groups and a correctly reconciled cleanup.

Ask the operator to have the CRM steward verify owner assignments, suppression and related records in staging before they act in production. For a suspected wrong merge, record the pack version, stop further imports and have the steward freeze the affected automation. If only a file was produced, withdraw that pack. If anything was applied in the CRM, have the steward use the independent backup and audit, including related activities, to restore the affected IDs. Record what they verified and when. Never infer identity, restore consent or open a source contact file.
