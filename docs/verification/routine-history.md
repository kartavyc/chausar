# Routine history and recovery

The run view answers who asked, what time was due and where to continue. The routine panel also keeps the decisions that produced no run. An owner can open a question in a child workflow, answer it there or in the panel, and return to the same history entry.

## Read an entry

- `due_at` is the latest occurrence covered. `at` is when Chausar recorded the decision. The scheduled rule and its effective time zone stay with the entry after edits. A manual request leaves the schedule alone.
- An agent or workflow request records the actor and requesting run from the kernel. A chat link requires access to the matching agent run in the same workspace. Owner scripts and clicks share the owner identity. Older rows can recover a caller from a matching run but never infer a past schedule from today's rule.
- A late skip does no work. An overlap leaves the earlier run alone. A quiet check can finish without starting a workflow. A failed check shows the reason and available recovery advice without offering to continue a nonexistent run.
- Review a failed run and continue it from the root. Completed steps and their receipts stay in place. A separate start can do that work again and asks for confirmation after failure or cancellation. A repeated keyed request returns the first run, even if it has failed. The engine still checks permissions for each request.

## Clock corrections

A claimed tick that becomes early waits again at the original time. An edit or a clock correction during the read-only check discards that observation. After a rewind, re-enabling or moving a routine advances past its latest recorded scheduled decision. This can leave a gap until the clock catches up. A skipped occurrence is a decision too.

A routine that catches up runs at most once for the latest due time. An on-time occurrence is excluded from the missed count. Counting stops at 10,000 occurrences, with the displayed lower bound adjusted when the latest was on time. The retained times still come from the end of the interval. Workflow schedules may separately choose to make up each of the latest 24 times.

## Local verification

The workflow crate's `routine_history` tests use a manual clock, a disposable database, an in-process shop and a simulated restart. They exercise concurrent requests, clock corrections, skipped and quiet checks, stale records, nested questions and continuing after a completed write. The `safety` suite checks attribution across approval levels. The UI's `routine-history.spec.ts` uses a temporary engine home, a scheduled question at phone width and a failing local lookup.

The behavior comparison used the local OpenBot scheduler and execution history for missed times and request identity, and the n8n path inventory for execution details and retry navigation. These checks exercise Chausar's own operations. They do not verify real provider deliveries, a physical sleep cycle or a transport distinction between owner clients.
