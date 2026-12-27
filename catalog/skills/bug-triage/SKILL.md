---
name: bug-triage
description: Use to turn a software problem into a reproducible issue for a product team.
---

# Bug triage

## Isolate one failure

1. Capture build, device, account role, initial state, expected result and observed result. Strip personal data, tokens and private paths. Keep separate reports separate unless the same steps trigger both.
2. Reduce the report to numbered actions using invented inputs. Identify the first observable divergence. Specify a clean control run with only one condition changed.
3. Separate frequency and affected users from severity. Flag data loss or a blocked core task even if it happened once. Record safe workarounds only if reported to work.

Return a short ticket title, setup, reproduction, control, impact, workaround and smallest missing observation. Mark untested steps as proposed. Do not reproduce on live data, conclude a cause without evidence or file the ticket.
