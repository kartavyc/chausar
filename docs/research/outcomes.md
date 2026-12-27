# What a person should be able to finish

Use this map for the changed desktop paths. Each row names the minimum number of cases in its test file. The proof is the assertion in the test, plus a saved file where indicated. A picture alone cannot verify permission checks, a finished export or a private workspace.

| Entry | Try to break the promise | Test | Minimum | Saved evidence |
| --- | --- | --- | --- | --- |
| Home → Review work | Filter by money and open the finding. Switch workspace and try as a paired reader. Refresh must read saved findings without launching AI. | home-work-review | 2 | desktop.png phone.png |
| Inbox → Review files | Change the last file before approval, then reject one midway through another attempt. Never continue past a changed version. | approval-batch | 3 | review.png |
| Inbox → More → Allow for one hour | Choose the hour on two pending requests with a fast desktop clock. Both use one deadline and at most ten further writes. Test the eleventh. | approval-window | 2 | hour.png |
| Chat → Sidebar | Delay the chat. Focus a button or search, let it load, then type. The new message field must not take focus. | shortcut-contrast | 4 | |
| Quick switch | Start parallel helpers and open by keyboard on a narrow sidebar. The visible words must work as the spoken button name. | sidebar-activity | 6 | activity.png |
| Chat → Stop | Stop a slow response. Preserve the queue, allow a correction and leave a newer teammate reply alone. | chat-stop-hold | 3 | |
| Chat → Edit queued message | Save different wording in another window. The older window must retain its edit without overwriting or releasing the new one. | chat-queue-conflict | 1 | conflict.png |
| Agents → Computers | Switch with number keys. Preserve drafts, personal shortcuts and reader restrictions. | agent-computers | 4 | numbered.png |
| Browser → Take over | Deny a reader, recover a lost frame and decline a request after restart. | browser-private | 3 | recovered.png |
| People → Personal and shared rooms | Reload and restart the local engine. Check access codes, personal spaces and the shared room separately. | two-people | 11 | two-members.png |
| Work → Overview | Open a finished task and its evidence. Change the task and check the overview again. | work-overview | 2 | proof.png |
| Content → Compare cuts | Annotate the longer ending and export the feedback without changing the clips. | content-compare | 1 | together.png |
| Content → Cut from words | Reorder passages, correct captions and inspect the exported media. | content-word-cut | 1 | cut.mp4 |
| Content → SEO link review | Import real-format local files. Exclude existing body links, switch destinations, recover a missing label, try a broken sitemap and export only checked rows. No website requests. | content-links | 2 | link-review-1440.png link-review-390.png |

## Repeat locally

Run from the repository root with dependencies and the media tools installed. Set `CHAUSAR_BIN` and `CHAUSAR_UI` to the engine and built screens from the same revision. Use a fresh results directory. The test harness supplies local workspaces, invented data and a scripted AI.

```sh
out=$(mktemp -d)
export PLAYWRIGHT_JSON_OUTPUT_NAME="$out/results.json"
(cd ui && node_modules/.bin/playwright test --reporter=list,json --output "$out/files")
node scripts/check-outcomes.mjs "$out/results.json" "$out/files"
```

Use `node scripts/check-outcomes.mjs --files` to list just the test files above. For a release, check the whole suite. Ask someone else to break each new promise with a change of account, a late response, a restart or a cancellation. Record the failing case before changing the product. Keep real-provider checks, OS permissions, signed distribution and commercial outcomes separate. No automated local result establishes those.

This practice draws on [Lauren Tan’s verification example](https://github.com/poteto/verification-skill-example) and [the Codez summary](https://x.com/0xCodez/status/2136936459206623630). The tests and evidence here are Chausar’s own.
