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

## Temporary checks

`routines.save` accepts `ends_at` in Unix milliseconds for `every` and `cron` schedules. The end must be in the future. A one-time schedule with a separate end is rejected. The editor displays the deadline in the device's local time and preserves its instant across workspace time zone changes. The schedule still uses the workspace or selected zone. Both the read-back and the approval hash include the deadline.

- Before the deadline, the normal missed-time policy applies. Only starts strictly before the deadline appear in the preview and calendar. The routine can have no remaining start and still be awaiting its cutoff.
- At or after the deadline, a tick cannot start work or make up a missed time. An observation that crosses the deadline is discarded. Missed slots before the cutoff are counted in one `missed` row. The `cutoff` entry has the original deadline in `due_at` and the actual decision time in `at`. A paused routine expires silently. An active or failing routine records one durable `routines.cutoff` event. A restart reconciles saved deadlines before the job runner starts.
- A scheduled agent returns a boolean `complete` and a `report`. Only `complete: true` on a successful scheduled agent step for the current routine body ends it early. A manual run, a test, a tool or workflow result, and ordinary reply text cannot finish it. The agent's report remains on the occurrence. The separate `completed` entry identifies the reporting run. An owner can call `routines.finish {id, expected?}` directly. The deadline wins a tie.
- Both endings stop future ticks and cancel open occurrences through normal workflow cancellation, including their pending approvals and linked agent jobs. Completed work and receipts remain. An external action already in progress may still take effect. A late result cannot restart the schedule. An ended check refuses new manual runs, tests, continuations and resume. Retrying an existing request key still returns its original run.
- To extend, remove or reopen a deadline, the owner saves the whole routine with the current `expected` revision. This includes switching to a one-time schedule. To reopen, choose a later deadline or clear it. An active extension keeps the interval and pending slot. Reopening starts a new interval. A paused editor leaves it paused. Changes record the previous and new deadline on `routines.deadline_changed`.

## Trials and handoffs

`routines.test {id, expected?, key?}` is an owner-only agent trial. It performs any configured preliminary read and asks in a separate work conversation with no tools. This uses the selected AI account as usual. It has its own request keys and history source `test`. It does not advance the schedule, suppress a scheduled start, set the change baseline, or count toward failure backoff. History links the result to its work thread.

For a workflow launched by a routine, `handoffs` on the history entry identifies failed agent steps, unchosen branches, stopped steps and downstream agents never reached after failure. Each item includes the child run, node, title, round when known and any recorded error. It follows the definitions saved with the runs. A preliminary check that kept the whole chain quiet has no handoffs.
