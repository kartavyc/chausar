# Spending limits and paid media

These checks use the Rust kernel, temporary homes, a manual clock and loopback HTTP services. The tests call registered operations as an owner, two agents with distinct run IDs and a workflow. They exercise policy and dispatch without starting a model or a workflow scheduler.

## Account spending ceiling (RZ-116)

The host owner's limit covers browser checkout and paid connector actions across workspaces. The connector test gives each of two workspaces its own USD 1.00 allowance and sets one daily account limit of USD 0.02. A search reserves its declared maximum of USD 0.02.

- A rate-limit refusal releases the reservation. While a new search waits for a response, the other workspace sees zero available. Direct, agent and workflow attempts there fail with `budget_exceeded` before reaching the service.
- An HTTP 502 leaves the reservation uncertain. The same request returns the same receipt ID without another search. The owner marks the attempt as having had no effect. Two competing requests then produce one confirmed search and one budget refusal. Both workspaces show USD 0.02 spent and zero remaining.

## Paid media (RZ-035)

Content counts paid pictures and videos per automated run and across open orders in the workspace. Direct orders use workspace capacity. Model charges are outside the account spending ceiling.

- An agent, a workflow and the owner queue identical requests. The owner lowers the per-run limit to zero before dispatch. The agent and workflow get failed receipts. Only the direct order reaches the service and contributes a finished estimate.
- A missing provider job ID leaves one image uncertain. Repeating the order returns the existing generation. A second agent, a workflow and the owner cannot use the occupied slot. Another workspace has no open units and cannot record this bill.
- Recording USD 0.09 in the original workspace replaces the pending estimate and releases the slot. The workflow, second agent and owner can each order an image in turn. Both agents and the workflow remain at their individual one-image limits even after all slots are free. The account limit set in the other workspace still has its full USD 0.01 available.

## Approval by media type

In Spending limit, choose **Edit media approvals and limits**. The same settings appear in Content under Generations. Select pictures, videos, speech or 3D models. The all-media switch takes priority and keeps your selection for later. Clearing a selection grants no permission. An automated order without a price always needs approval. Free speech on the computer and price checks do not spend money.

Workflow previews separate required approval from possible approval. Totals use each known estimate once per step, with currencies kept separate. Confirming a direct order covers only that order. Tightening a rule stops unapproved work before submission. Check any order already sent with the provider, even if its status is uncertain.

## Reproduce locally

From the repository root with cached dependencies, run the three integration suites together.

```sh
base=$(mktemp -d)
export TMPDIR="$base" CHAUSAR_HOME="$base/chausar" CODEX_HOME="$base/codex"
mkdir -p "$CHAUSAR_HOME" "$CODEX_HOME"
unset CHAUSAR_LIVE_CODEX_HOME
cargo test --locked --offline -j1 -p chausar-connect --test research \
  -p chausar-content --test generation -p chausar-kernel --test spending_limit -- --test-threads=2
```

These checks do not exercise a browser checkout, a standalone wallet, real provider billing, merchant settlement or matching a live invoice. An owner-entered amount is a local record. A connector receipt tracks the attempted action at the declared maximum.
