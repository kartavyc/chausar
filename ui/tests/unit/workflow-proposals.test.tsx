import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { WorkflowDraft } from "@/contracts";
import { agentFocus, latestDraft, suggestionKey } from "@/features/workflows/agent-focus";
import { Changes } from "@/features/workflows/changes";
import { defOf } from "@/features/workflows/model";
import { proposedChanges } from "@/features/workflows/proposal";
import { starters } from "@/features/workflows/starters";
import { prefs } from "@/kit/prefs";

const initial = prefs.get();
afterEach(() => prefs.set(initial));

it.each(["en", "hi"] as const)(
  "builds fresh, editable %s definitions with no send or paid step",
  (language) => {
    prefs.set({ ...initial, language });
    const [mail, morning] = starters();
    const input = mail!.definition.nodes[1]!.config?.input;
    expect(mail!.definition).toMatchObject({
      nodes: [
        { kind: "trigger", config: { on: "message", channel: "any_email" } },
        {
          kind: "tool",
          config: {
            tool: "inbox.draft",
            input: {
              reply_to_message_id: "{{ trigger.message_id }}",
              thread_id: "{{ trigger.thread_id }}",
              route: "{{ trigger.event.reply_route }}",
              to: "{{ trigger.from }}",
              text: mail!.sample,
            },
          },
        },
      ],
      edges: [{ from: "start", to: "draft" }],
    });
    expect(input).not.toHaveProperty("from");
    expect(morning!.definition.nodes.map((n) => n.kind)).toEqual(["trigger", "human", "end"]);
    expect(morning!.definition.nodes[0]!.config).toMatchObject({
      schedule: { cron: "0 9 * * 1-5" },
      skip_if_running: true,
    });
    expect(morning!.definition.edges.at(-1)).toEqual({ from: "priority", port: "keep", to: "result" });
    expect(morning!.definition.nodes.at(-1)!.config).toEqual({
      result: "{{ nodes.priority.output.values.goal }}",
    });
    expect(mail!.sample).toContain(language === "en" ? "Thanks" : "धन्यवाद");
    expect(starters()[0]!.definition.nodes[1]!.config).not.toBe(mail!.definition.nodes[1]!.config);
  },
);

const base = defOf({
  nodes: [
    { id: "a", kind: "trigger", title: "Begin" },
    { id: "b", kind: "end", title: "Old" },
  ],
  edges: [{ from: "a", to: "b" }],
});
const next = defOf({
  nodes: [
    { id: "a", kind: "trigger", title: "Arrival" },
    { id: "c", kind: "end", title: "New", config: { result: "Sample" } },
  ],
  edges: [{ from: "a", to: "c" }],
});
const draft: WorkflowDraft = {
  id: "draft",
  workflow_id: "wf",
  state: "writing",
  updated_at: 1,
  created_at: 1,
  prompt: "Rename",
  draft: {
    title: "Test",
    explanation: "",
    definition: next,
    problems: [],
    questions: [],
    changes: [
      { kind: "changed", field: "title", node: "a", text: "", before: "Begin", after: "Arrival" },
      { kind: "added", node: "c", text: "" },
      { kind: "removed", node: "b", text: "" },
      { kind: "connected", node: "a", text: "" },
      { kind: "disconnected", node: "a", text: "" },
    ],
  },
};

it("compares named connections once per source and preserves removed steps for inspection", () => {
  const changes = () => proposedChanges(base, next, draft.draft!.changes);
  expect(changes()).toMatchObject([
    { text: "Renamed Begin to Arrival", before: "Begin", after: "Arrival" },
    { text: "Added step New", after: next.nodes[1] },
    { text: "Removed step Old", before: base.nodes[1] },
    { text: "Changed connections from Arrival", before: "Begin → Old", after: "Arrival → New" },
  ]);
  expect(agentFocus(base, base, draft)).toEqual(["a", "b"]);
  expect(agentFocus(base, next, draft)).toEqual([]);
  prefs.set({ ...initial, language: "hi" });
  const html = renderToStaticMarkup(
    <Changes list={changes()} showRemoved showDetails describe={(c) => c.text} onPick={() => {}} />,
  );
  for (const part of [
    "Begin का नाम बदलकर Arrival किया",
    "कदम New जोड़ा",
    "कदम Old हटाया",
    "पहले",
    "बाद में",
    "Sample",
  ])
    expect(html).toContain(part);
});

it("recognises a real correction under the same id and rejects late snapshots after stop", () => {
  const progress = { ...draft, doing: "Putting mistakes right", updated_at: 2 };
  const corrected = { ...progress, draft: { ...draft.draft!, definition: base }, updated_at: 3 };
  const stopped = { ...corrected, state: "cancelled" as const };
  expect(suggestionKey(progress)).toEqual(suggestionKey(draft));
  expect(suggestionKey(corrected)).not.toEqual(suggestionKey(progress));
  expect(suggestionKey({ ...corrected, state: "ready" })).toEqual(suggestionKey(corrected));
  expect(latestDraft(corrected, stopped, draft.id)).toBe(stopped);
  expect(suggestionKey(stopped)).toBeUndefined();
  expect(latestDraft(stopped, { ...corrected, updated_at: 10 }, draft.id)).toBe(stopped);
  expect(agentFocus(base, base, stopped)).toEqual([]);
});
