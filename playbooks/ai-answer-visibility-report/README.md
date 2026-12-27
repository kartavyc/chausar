# AI answer visibility report

Sell a private, dated audit of where a local or niche business appeared in an agreed sample of AI answers. The package takes owner-supplied captures, reconciles them against the frozen method, and prepares a Markdown report and a CSV evidence ledger for owner review.

## Install and run

1. Set the fixed wave fee, tax treatment and due days with the operator. Keep the weekly reply routine paused unless you want to handle permissioned introductions through your connected mailbox. Add a **Visibility introduction** when an owner asks or consents to a referral. **Queue permissioned inquiries** creates the engagement and prepares one reply for your approval.
2. Open the **Visibility engagement**. Record the public identity, buyer's question and market. Move the engagement to scoped, render the `scope-quote` message for the engagement, and agree the price and collection method privately. Record the dated agreement, designated collector and billing organisation. Mark it commissioned.
3. Create a **Prompt panel** linked to the engagement. Paste the design JSON in **Proposed design JSON**. Publish **Freeze a prompt panel** if it is a draft, then run it with the panel record ID. Review and freeze the method before collection. Share the approved design and capture instructions with the collector.
4. Create an **Observation wave** with the same billing organisation, the panel and the inclusive UTC collection dates. Paste the redacted capture JSON array in **Owner-supplied observation ledger JSON**. For a repeat, give the earlier approved or delivered wave's ID in **Earlier approved wave record ID**. Publish **Prepare a private report** if it is a draft and run it with the wave record ID.
5. Read the report preview against the evidence. If the wave is partial, confirm that the buyer accepts the coverage before approval. Open both files listed on the approved wave. Hand them off via the agreed private channel yourself, enter a dated delivery reference, then move the wave to delivered. Use a new wave and a clear correction note for any replacement after a report leaves. Agree separately whether a replacement carries a fee.
6. After the month of handoff closes, run **Review the delivered wave invoice** for that wave. Match it to the agreed quote before choosing issue. Use the issued invoice and its cover note for the private billing handoff.

For the quote or other standalone templates use `playbooks.render` with the installation ID, message ID and the relevant record ID. For an interrupted approval run, retry the failed run to resume the same file write. Rerunning an already approved wave leaves its files alone.

## Panel design

The example at `fixtures/riverloom.yaml` contains a full fictional two-surface design and two sets of observations. Start a pilot with five exact questions across at least three of `discovery`, `comparison`, `budget`, `trust` and `fit`. Ask about the service and market in buyer language. Use neutral wording to avoid counting brands that the prompt itself supplied.

- `revision` is your label for the method. `repeats` is three to five. Use five to thirty prompts, with `id`, `intent` and exact `text`.
- For each of one to four `surfaces`, record a short `id`, actual consumer `product`, `model` as displayed (or “not shown”), `mode`, `locale`, `location` and `session` (`fresh_guest` or `fresh_authorized_session`). Keep product generations or modes distinct. Use a fresh conversation per repeat, with relevant personalization/history disabled if available under the agreed method.
- `aliases` lists additional approved client names, including language/script variants. The engagement's trading name is included automatically. `rivals` is an array of up to five entries with `id`, `name` and `aliases`. Supply an empty array where you have none. IDs start with a lowercase letter and may contain digits and hyphens. They are at most 20 characters. Resolve shared aliases before freezing. Clone the panel and refreeze any time the prompts, identities or conditions change.

## Capture JSON

Paste a JSON array. Each row identifies a frozen `surface`, `prompt` and numeric `repeat`. Use a distinct `capture_ref` pointing at the timestamped excerpt or screenshot kept by the owner. `captured_at` must be after approval of the method and use UTC to the second, such as `2026-12-17T07:01:00Z`.

```json
[
  {
    "surface": "cedar",
    "prompt": "discovery",
    "repeat": 1,
    "captured_at": "2026-12-17T07:01:00Z",
    "capture_ref": "2026-12-17/cedar/discovery/1",
    "status": "answered",
    "conditions_match": true,
    "answer": "Ask Riverloom Blinds in Pune about woven shade repairs.",
    "attribution": [
      {
        "brand": "client",
        "verdict": "confirmed",
        "quote": "Riverloom Blinds in Pune",
        "basis": "Trading name, business service and market agree."
      }
    ],
    "citations": ["https://trade-index.example/blinds"]
  },
  {
    "surface": "cedar",
    "prompt": "discovery",
    "repeat": 2,
    "captured_at": "2026-12-17T07:02:00Z",
    "capture_ref": "2026-12-17/cedar/discovery/2",
    "status": "no_response",
    "note": "The provider timed out without returning answer text."
  }
]
```

For an answer, copy the full redacted text and only URLs displayed as citations. Use empty arrays when there are none. Confirm matching capture conditions, then add one verdict for each entity whose approved alias occurs in the answer. Exact word-bounded aliases are compared after Unicode NFKC normalization, lowercasing and whitespace folding. Record a verbatim excerpt containing the alias and explain which actual entity it denotes. The available verdicts are `confirmed`, `ambiguous` and `different_entity`. See `fixtures/riverloom.yaml` for an optional `fact` row with the disputed exact quote, an owner-checked reference URL and an explanatory note. Use `no_response`, `no_feature`, `blocked`, `wrong_context` or `unusable` for a logged gap and explain the reason. Leave a slot out of the submitted array when you have no evidence of an attempt. The report counts it as unsupplied.

The workflow supports up to 600 planned slots within the panel bounds, up to 31 days per wave, 8,000 UTF-16 code units of answer text per slot, and 150,000 code units of serialized evidence per wave. Larger evidence sets require a smaller panel agreed before collection. Keep issued packs private and retain the approved workspace record as the exact text source, since the CSV adds a protective apostrophe to formula-like cells.

## What the service measures

Each surface gives confirmed mentions out of its usable answers. Three usable answers are required to show a rate. The pack shows missing slots separately, and ties rival mentions, ambiguous matches, and sources to individual slot IDs. A trend needs the same frozen panel and billing customer, a prior approved or delivered snapshot, non-overlapping windows, and complete coverage of that surface in both waves. The result shows percentage-point change by surface. There is no pooled score. The sampling frame and changing assistant behavior limit what can be inferred beyond the observed sessions.

The owner collects captures with appropriate access, verifies source and referent context, confirms private-use permission, checks redactions, accepts partial delivery, sends the files and issues the invoice. The package does no provider querying, web crawling, source checking, publication, or automatic client report handoff.
