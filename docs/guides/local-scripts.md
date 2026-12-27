# Give an agent work from a local script

Use these commands only with scripts you trust as much as the workspace owner.
The command line uses the running engine's existing owner access. It has no
separate account or per-agent permission switch. A program running under your
computer login can also make other owner calls. Never share your Chausar home,
copy its token into a command or give an untrusted program access to it.

## Ask and return later

On a Mac, set the path once in a terminal and list the workspaces.

```sh
bin="/Applications/Chausar.app/Contents/MacOS/chausar"
"$bin" call workspaces.list
```

Copy a workspace ID into `ws`. Choose an agent from that workspace. Use its ID
if several agents have the same name.

```sh
ws="ws_..."
"$bin" call agents.list --workspace "$ws"
printf '%s\n' 'Draft a checklist for a product photograph.' |
  "$bin" ask Asha --workspace "$ws" --id photo-1 --wait --timeout 90
```

The question comes from standard input. A file works too. Omit `--wait` to get
a run ID straight away, then check that ID whenever you want.

```sh
"$bin" ask Asha --workspace "$ws" --id photo-2 < brief.txt
"$bin" result run_... --workspace "$ws" --wait
```

Both shortcuts use only the local engine for this home. They ignore
`CHAUSAR_URL`, reject non-local addresses and do not follow redirects. They
print JSON. A successful answer has `state` set to `done` and a `text` field.
The wait defaults to 1,800 seconds. You may choose 1 to 86,400 seconds.

| Exit | Meaning |
| --- | --- |
| 0 | Accepted, checked or complete. Check the state before treating it as finished. |
| 1 | Error, stopped or failed. Check the message and existing work before retrying. |
| 2 | Invalid command syntax. |
| 3 | Wait expired. Use the returned run ID. Work continues. |
| 4 | Needs attention, such as a question, approval, sign-in or budget limit. |

Reuse the same `--id` in the same workspace for the identical request if a
connection drops. A changed question, caller, agent or tool list is refused.
An old key that cannot be verified is also refused. Check earlier work before
using a new ID. Without an ID each new request starts new work.

No tools are allowed by default. Give the agent an exact tool name with
`--tool messages.ask` to let it ask you a question. Repeat `--tool` for each
additional tool. Existing limits and approvals still apply. An AI request can
use your connected provider's allowance even when no tools are allowed.

## Answer questions and review requests

When a run needs a person, check the `waiting` list in its result. Answer an
ordinary question using its ID. Keep sign-ins and private details in the app.

```sh
printf '%s' '{"id":"...","answer":"Use the blue background"}' |
  "$bin" call messages.answer - --workspace "$ws"
"$bin" call approvals.list '{"state":"pending"}' --workspace "$ws"
printf '%s' '{"id":"...","approve":false}' |
  "$bin" call approvals.answer - --workspace "$ws"
```

To approve, first read the current details with `approvals.get` and have a
person verify the destination, exact content and cost. Use that approval ID,
`approve` set to true and its exact `facts.bound` as `seen` in
`approvals.answer`. If anything changed, stop and review again. Never make a
script approve everything in the list.

## Manage recurring work

```sh
"$bin" call routines.list --workspace "$ws"
printf '%s' '{"id":"..."}' | "$bin" call routines.run_now - --workspace "$ws"
printf '%s' '{"id":"..."}' | "$bin" call routines.history - --workspace "$ws"
```

A manual start can use paid services. Read the routine first. For other
operations such as `agents.create`, `agents.update` and `routines.save`, use
`call` with JSON on standard input. That generic owner command honors
`CHAUSAR_URL` and `--url`. Leave them unset for the local engine.
Check the [client protocol](../protocol.md) and [operation types](../../ui/src/contracts.ts)
for the exact inputs. Treat all outputs as private even when obvious tokens
have been removed.

## Check a library version offline

Ask an agent with file access to check a TypeScript definition before writing
code. For example, ask it to “check BoxOptions in @demo/packing 1.2.3 under
shop/node_modules and cite the source lines”. You can also ask the engine
directly.

```sh
printf '%s' '{"path":"shop/node_modules/@demo/packing/package.json","api":{"package":"@demo/packing","release":"1.2.3","query":"BoxOptions"}}' |
  "$bin" call files.read - --workspace "$ws"
```

Choose a package inside the workspace or a folder already linked in Files.
A copied folder with the original package.json and its declaration files also
works. Keep their relative paths. A package name such as `packing` works
without a scope, too. The name and exact release must match the local
manifest. Use one identifier such as `BoxOptions` or `size` per request.

Results are excerpts with the local file paths, file revisions and line
numbers. Chausar checks common declaration entry points and follows simple
relative imports and exports inside the same package. It reads up to 2 MiB
per declaration file, 6 MiB total, and checks at most 48 candidate paths.
A missed match can mean the definition is outside those limits, an export is
indirect, or a different package supplies the type. Inspect the original
files before relying on an excerpt. The lookup never installs packages,
runs their code or looks online. If you ask a connected AI to use the result,
your usual provider settings apply.
