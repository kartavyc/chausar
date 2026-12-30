# Chausar UI

React 19, TypeScript strict, Vite, Tailwind 4. A client of the engine and nothing more: every read and every button is an operation.

```sh
cargo build -p chausar-cli                 # once, and when Rust changes
# Never the owner's ~/.codex: every run there shows in their Codex app. Use a stand-in model.
CHAUSAR_HOME=$(mktemp -d) CODEX_HOME=$(mktemp -d) cargo run -p chausar-cli -- serve --addr 127.0.0.1:4690
cd ui && npm install
CHAUSAR_URL=http://127.0.0.1:4690 PORT=5190 npm run dev
open "http://localhost:5190/#token=$(cat "$CHAUSAR_HOME/owner.token")"
npm run check                              # types, lint, format, unit tests
npm run e2e                                # real engine, real browser, screenshots
```

Parallel browser tests ask the OS for free local ports by default. To debug a service at a known address, set `CHAUSAR_E2E_PORT` to the start of an unused range and reserve at least 80 ports for a four-worker run. An engine restart reuses the test window’s original address. A new process must announce its own address in its temporary home before the test contacts it.

Browser tests and pictures (`tests/e2e`, `tests/look`) start every engine with its own empty
`CHAUSAR_HOME` and `CODEX_HOME` (`tests/e2e/engine.ts`) and answer with the stand-in AI in
`tests/e2e/ai.ts`. Keep it that way: nothing in a test may reach a real AI account.

## Add a screen

Copy `src/features/activity/`, the worked example. One folder, no shared file to edit:

```
src/features/<area>/
  index.ts        defineFeature({...}): title, icon, sidebar group, address, what it needs
  screen.tsx      default export, loaded when first opened
  *-panel.tsx     optional side-panel view of one record
  hi.ts           export const hi = { "English text": "हिन्दी" }
```

1. **index.ts** says which operations the area `needs`. Until the engine has them the area does not appear, so you can commit a screen before its crate lands. `group` is `run` or `setup`. `inUse` keeps an empty area out of the sidebar until it holds something; search always finds it.
2. **Read** with `useOp("money.summary", { from, to })`. It stays current by itself: the engine's events refetch by topic (`src/engine/topics.ts`; add `topics: [...]` at the call if it reads other areas' records). Never poll, never write a refresh button.
3. **Act** with `const pay = useAction("money.payment_record")`, then `pay.mutate(input)`. Failures show themselves. Pass `busy={pay.isPending}` to the button.
4. **Show** with `<Page>`, `<Section>`, `<List>/<Row>`, `<Table>`, and `<Load query={q} empty={<Empty/>}>` for the loading, error and empty states.
5. **Live** token streams, frames and progress: `useSignal(channelId, (s) => ...)`.
6. **State worth keeping** (filter, tab, open record) goes in the address with `useQueryValue("view")`. Open a record beside the work with `openPanel("invoice", id)`.

Types come only from the engine: run `scripts/contracts.sh` when your crate lands. Nothing is typed by hand ahead of it.

## Five patterns to copy

The owner approved the look from Home, a chat, an approval and the team page (`docs/screenshots/`). These five cover almost every screen. Open the file and follow it; if yours needs something else, ask before inventing it.

**A list** (`features/work/screen.tsx`). Rows on the page, not in a card. The name opens it, the second line says what matters, facts sit at the right edge. Groups are in the order the person should act.

```tsx
<Section title={t("Needs your help")} aside={<span className="nums">{list.length}</span>}>
  <List>
    {list.map((x) => (
      <Row
        key={x.id}
        lead={<Face agent={agentOf(x)} />}
        title={x.title}
        sub={x.problem ?? agentOf(x)?.name}
        meta={x.due_at && t("Due {day}", { day: date(x.due_at) })}
        onOpen={() => openPanel("task", x.id)}
      />
    ))}
  </List>
</Section>
```

**A record** (`features/work/task-panel.tsx`). Opens in the side panel, so the list stays. Name, state in words, what you can do now, then facts, then the long parts. Leave out what is empty: `Facts` drops rows without a value.

```tsx
<Panel title={t("Task")}>
  <h3 className="text-lg font-semibold text-balance">{x.title}</h3>
  <StateLabel state={x.state} words={taskWords} />
  <div className="my-5 flex flex-wrap gap-2">
    <Button kind="primary" busy={again.isPending} onClick={...}>{t("Try again")}</Button>
  </div>
  <Facts rows={[[t("Due"), x.due_at && date(x.due_at)], [t("Done when"), x.outcome]]} />
</Panel>
```

**A form** (`features/work/new-task.tsx`). A short dialog. The label is always visible, optional fields say so, the engine's message goes under the field it is about, and the button says what will happen (`Add and start`, not `Submit`). One value that can change by itself saves when you leave it instead (`features/settings/workspace.tsx`).

```tsx
const create = useAction("tasks.create", { onSuccess: onClose });
<Field label={t("What needs doing")} error={create.error?.message}>
  <Input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} />
</Field>
<Field label={t("Due")} optional>...</Field>
```

**An empty screen.** One sentence and the button that fills it. If nothing can be done here, only the sentence.

```tsx
<Load query={tasks} empty={
  <Empty title={t("No tasks yet")} action={<Button onClick={open}>{t("Give someone a task")}</Button>} />
}>
```

**An approval.** Never build your own. When an action needs a yes the engine answers with an `approval_id`: the shell shows it with a button to open it, and it appears on Home. To show one in place use `<ApprovalById id={id} />` from `@/features/approvals/by-id`. What makes it good is in your crate: a `Facts.summary` that says who and what ("Send an email to Asha Traders"), because that sentence is also the line people read in chat and in history.

## The kit (`@/kit`)

| Need                | Use                                                                                                                            |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| Screen, parts of it | `Page` (`width` reading, wide, full; `tools` for the filter bar; `flush` for canvases), `Section`                              |
| Many things         | `List` + `Row`, or `Table` (sorting, ticking, totals, right-click; draws only what is visible)                                 |
| One thing           | `Facts`, `Panel` from `@/shell/panel`                                                                                          |
| Buttons             | `Button` (`kind`, `busy`, `why` it cannot be pressed), `IconButton`, `Menu`, `ContextMenu`                                     |
| Typing and choosing | `Field` around `Input`, `Textarea`, `Select`, `MoneyInput`; `Switch`, `Checkbox`, `Segmented`, `Choices`, `SearchField`        |
| Asking and telling  | `Dialog`, `Popover`, `Sheet`, `await confirm({...})`, `toast(...)` (prefer undo to asking)                                     |
| State               | `StateLabel` for an engine state, `Status` for your own words, `Count`, `Progress`, `Spinner`, `Empty`, `ErrorNote`, `Waiting` |
| Words and numbers   | `t`, `tn`, `money`, `count`, `percent`, `when`, `date`, `duration`, `<Time>`, `<Elapsed>`                                      |
| Text from a model   | `Markdown`. Structured output: `View` from `@/kit/view`. Never raw HTML                                                        |
| Charts              | `@/kit/chart`                                                                                                                  |

## How it looks

Ordinary, well-made parts, mostly ink, white and grey, with generous space. The owner's decisions are in `docs/design/brand.md`. Names for every colour are in `src/styles/tokens.css`, by meaning; a hex value in a screen is a mistake.

- **Green** (`accent`) is the main action and work going on now: `bg-accent text-accent-ink` for the one primary button, `text-accent-text` for words. **Amber** (`wait`) is only "needs you". **Red** (`fail`) is only trouble. Finished things are quiet grey. `sales mkt prod money ops` are for the rare place where sides of the business must be told apart, never a status.
- **Status** is a line icon and words: `<StateLabel state={x.state} />`, with your own words if you have better ones. Never colour alone.
- **The logo** appears in the sidebar and on start-up. `<Working>` is the logo with its green tile moving: once on a screen, where Chausar is working. Everything else that waits uses `<Spinner>`.
- **How far along** is `<Progress value={4} of={7} label="..." />`, for plans and goals, with the figures in words beside it.
- **People and agents** are initials on a soft square: `<Avatar name="Asha Traders" />`, `<Face agent={a} />`.
- **Empty screens** are one short sentence and a button. No pictures.
- Text goes `text-fg`, `text-fg2`, `text-mute`. Grounds go `bg-bg`, `bg-surface` (things to act on), `bg-inner` (inside them), `bg-hover`. `text-link` is for links in running text.
- One primary button per view. Cards only for things you can pick up or act on; everything else is rows.
- Numbers in tables and money are tabular and right-aligned. Money comes as `Money` and leaves through `money()`.
- Say it once, in plain words, sentence case. No paragraphs explaining the screen, no exclamation marks, no emoji, no em dashes. Errors say what happened and what to do next.
- Every string through `t()`. Hindi runs about 15% longer: let things wrap or truncate on purpose.
- `J`, `K` and Enter walk any `List` already. Anything you can drag or right-click also needs a button or a menu.
- Check 1440, 1024 and 390 wide, light and dark, keyboard only. Touch targets grow by themselves through the `touch:` variant in the kit.
- Motion under 200 ms, only to show where something came from or went.

The first colour names (`peacock`, `ink-2`, ...) still work from `old-names.css` and go at integration.

### Standalone sample workspace

Run `npm run demo` in this folder to build the English and Hindi interview planner under `../target/demo/` and exercise it with Playwright. Serve that directory as static files from a separate origin. The app and sample use the same schedule calculation. The standalone page has no engine, account, cookies, provider calls or message delivery. Its content policy blocks network connections and form submissions. The test intercepts asset requests and rejects external traffic.
