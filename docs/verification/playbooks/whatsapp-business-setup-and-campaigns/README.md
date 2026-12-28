# WhatsApp Business playbook verification

The implementation uses the December brief for WhatsApp Business catalogue, replies and permissioned broadcasts. It narrows the executable service to a single owner-operated app pilot and keeps migration and multi-agent Business Platform deployments as separate assessments.

## Local check

Ran the existing `target-parity-local/round-b/merged27c/bin/chausar` with fresh temporary Chausar and Codex homes, `CHAUSAR_KEY=file`, and `CHAUSAR_LIVE_CODEX_HOME` unset.

```sh
target-parity-local/round-b/merged27c/bin/chausar playbook check \
  --home "$CHAUSAR_HOME" --json --strict playbooks/whatsapp-business-setup-and-campaigns
```

| Scenario | Passed steps | Evidence |
|---|---:|---|
| `first-shop-and-pilot` | 49 | An owner-verified storefront, exact approved offer, a stop after copy approval, hold/recheck and one handoff. The observation reconciles three attempted keys as one delivered, one failed and one unresolved. It records one reply and one stop. A wrong-account observation is refused. Billing produces one issued invoice even when the billing workflow runs again. |
| `incomplete-or-ineligible` | 23 | Refuses a multi-agent Platform setup and a scraped list. Holds missing offer facts, different signup wording and stale preview or suppression evidence. The Hindi promotional draft retains the stop instruction. |
| `duplicate-and-copy-edit` | 24 | Refuses a duplicate campaign reference and conflicting permission rows. Requires another review for changed copy, prevents a second pilot window for the same shop, and refuses an attempt timestamp outside the issued window. Reconciles an entirely unattempted batch. |

The strict verdict passed with zero errors, warnings or blocked checks. Across the three scenarios the sandbox recorded one email to the owner who asked for a setup conversation and zero WhatsApp messages. All choices, consent records, screenshots and app observations in the scenarios are synthetic. [Reviewed output](reviewed-output.md)

## What still needs an owner

The shop operator verifies feature availability and platform charges on their device, enters settings, checks the underlying consent and opt-out evidence, does the last live stop check, releases the campaign, and records the app activity. The reservation prevents a second workflow-issued pilot on the same shop record. A change outside Chausar after the final check can still affect the manual action. If issuance was interrupted after reservation, the owner checks the workflow history and the app before doing anything further. No connector validates the screenshots or delivery status.

The service has a local fixed-fee example. Preparation time, review time, labour and drafting cost are estimates. Time the first three pilots, replace the labour assumption with the desk's cost and use actual drafting usage. Verify current app limits, branding or commerce rules, privacy requirements and actual provider rates before offering a live service.
