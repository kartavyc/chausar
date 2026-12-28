import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { RoutineLog, RoutineRow } from "@/contracts";
import { EngineError } from "@/engine";
import { RoutineReply, canReviewReply, useRoutineReply } from "@/features/routines/reply";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const engine = vi.hoisted(() => ({ call: vi.fn(), owner: true, route: "pinned" }));
/** id, address, name, group chat */
const chats: Record<string, [string, string, string, boolean?][]> = {
  telegram: [
    ["direct", "42", "Nila"],
    ["group", "-4", "Group", true],
  ],
  slack: [
    ["dm", "D0SYNTH", "Asha"],
    ["dm-thread", "D0SYNTH:17.5", "Thread"],
    ["room", "C0SYNTH", "Channel"],
  ],
  whatsapp: [["phone", "+10000000000", "Ravi"]],
};
const targets: Record<string, { thread_id: string; app?: "slack" | "whatsapp" }> = {
  direct: { thread_id: "direct" },
  dm: { thread_id: "dm", app: "slack" },
  phone: { thread_id: "phone", app: "whatsapp" },
};
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => engine.call,
  useHasAll: () => true,
  useStatus: () => ({ state: "online" }),
  useWorkspace: () => ({ id: "ws" }),
  useOp: (op: string, input: { channel?: string; id?: string }) => ({
    data:
      op === "people.me"
        ? { host_owner: engine.owner }
        : op === "inbox.threads"
          ? (chats[input.channel!] ?? []).map(([id, external_thread, person_name, group_chat]) => ({
              id,
              external_thread,
              person_name,
              group_chat,
              connection_id: "bot",
              last_inbound_at: 5,
            }))
          : { ...review.target, destination: { ...targets[input.id!], route: engine.route } },
  }),
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  Link: ({ children, to }: { children: ReactNode; to: string }) => <a href={to}>{children}</a>,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Switch: ({
    onChange,
    checked,
    label,
  }: {
    onChange: (v: boolean) => void;
    checked: boolean;
    label: string;
  }) => <button onClick={() => onChange(!checked)}>{label}</button>,
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (v: string) => void;
  }) =>
    options.map((o) => (
      <button key={o.value} onClick={() => onChange(o.value)}>
        {o.label}
      </button>
    )),
}));
const destination = { thread_id: "direct", route: "pinned" };
const routine: RoutineRow = {
  id: "r",
  workspace_id: "ws",
  revision: "v1",
  state: "active",
  title: "Seedlings",
  do: { prompt: "Count plants" },
  hash: "body",
  when: "Hourly",
  schedule: { every: "1h" },
  telegram_reply: destination,
  failures: 0,
  created_at: 1,
  updated_at: 1,
  reads: [],
  waits: [],
};
const log: RoutineLog = {
  id: 1,
  routine_id: "r",
  at: 1,
  due_at: 1,
  run_id: "run",
  thread_id: "work",
  outcome: "done",
  source: "schedule",
  provenance: { by: "system:routines", reply_hash: "body" },
};
const review = {
  request: { run_id: "run", expected: "v1" },
  target: { destination, recipient: "42", account_id: "123", connection_id: "bot", handle: "@garden" },
  text: "Six plants",
};
const original = prefs.get();
afterEach(() => {
  engine.call.mockReset();
  engine.owner = true;
  engine.route = "pinned";
  prefs.set(original);
  vi.unstubAllGlobals();
});

function mount() {
  const page = new Document();
  const view = Object.assign(new EventTarget(), {
    document: page,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  page.defaultView = view;
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", page);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  return {
    host,
    render: (child: ReactNode) => act(async () => root.render(<TipProvider>{child}</TipProvider>)),
    click: async (name: string) => {
      const [button] = host.find((el) => el.tagName === "BUTTON" && el.textContent === name);
      expect(button, name).toBeDefined();
      await act(async () => void dispatch(host, button!, "click", { button: 0 }));
    },
    close: () => act(() => root.unmount()),
  };
}
function Picker({ saved }: { saved?: RoutineRow }) {
  const choice = useRoutineReply(saved, true);
  return (
    <>
      {choice.field}
      {choice.problem}
      <output>{choice.destination?.route}</output>
    </>
  );
}
it("defaults off and selects only a direct conversation, with the bot and recipient visible", async () => {
  const s = mount();
  await s.render(<Picker />);
  expect(s.host.textContent).not.toContain("Nila");
  await s.click("Review final replies for a linked app");
  expect(s.host.textContent).not.toContain("Group");
  await s.click("Nila · 42");
  expect(s.host.textContent).toContain("@garden");
  expect(s.host.textContent).toContain("pinned");
  await s.close();
});
it("requires a new choice when the saved route changes and hides private or ineligible runs", async () => {
  const s = mount();
  engine.route = "changed";
  await s.render(<Picker saved={routine} />);
  expect(s.host.textContent).toContain("Clear the selection");
  expect(s.host.find((n) => n.tagName === "OUTPUT")[0]?.textContent).toBe("");
  expect(canReviewReply(routine, log)).toBe(true);
  for (const outcome of ["failed", "stopped", "nothing_new", "quiet", "started"] as const)
    expect(canReviewReply(routine, { ...log, outcome })).toBe(false);
  expect(canReviewReply({ ...routine, state: "paused" }, log)).toBe(false);
  expect(canReviewReply({ ...routine, hash: "changed" }, log)).toBe(false);
  expect(canReviewReply(routine, { ...log, source: "test" })).toBe(false);
  expect(canReviewReply(routine, { ...log, recovery: "Private input" })).toBe(false);
  await s.close();
});
it("confirms just the reviewed reply and never offers an automatic retry after an unknown delivery", async () => {
  const s = mount();
  engine.call
    .mockResolvedValueOnce(review)
    .mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "Check the receipt." }));
  await s.render(<RoutineReply r={routine} runId="run" />);
  await s.click("Review Telegram reply");
  expect(engine.call).toHaveBeenCalledExactlyOnceWith("routines.review_reply", review.request);
  expect(s.host.textContent).toContain("Six plants");
  expect(s.host.textContent).toContain("@garden");
  await s.click("Send to Telegram");
  expect(engine.call).toHaveBeenLastCalledWith("routines.send_reply", review);
  expect(s.host.textContent).toContain("Check in Inbox");
  expect(s.host.textContent).not.toContain("Review Telegram reply");
  expect(s.host.textContent).not.toContain("Sent to Telegram");
  await s.close();
});
it("drops the review after a revision or owner change, including in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const s = mount();
  engine.call.mockResolvedValue(review);
  await s.render(<RoutineReply r={routine} runId="run" />);
  await s.click("Telegram पर भेजने से पहले जवाब देखें");
  expect(s.host.textContent).toContain("Six plants");
  await s.render(<RoutineReply r={{ ...routine, revision: "v2" }} runId="run" />);
  expect(s.host.textContent).not.toContain("Six plants");
  engine.owner = false;
  await s.render(<RoutineReply r={routine} runId="run" />);
  expect(s.host.textContent).toBe("");
  expect(engine.call).toHaveBeenCalledOnce();
  await s.close();
});

it.each([
  ["queued", "Queued in Inbox"],
  ["sent", "Sent to Telegram"],
])(
  "shows the %s result only after confirmation and links to the selected Inbox conversation",
  async (state, message) => {
    const s = mount();
    engine.call.mockResolvedValueOnce(review).mockResolvedValueOnce({ state, message_id: "m" });
    await s.render(<RoutineReply r={routine} runId="run" />);
    await s.click("Review Telegram reply");
    expect(s.host.textContent).not.toContain(message);
    await s.click("Send to Telegram");
    expect(s.host.textContent).toContain(message);
    expect(s.host.find((n) => n.tagName === "A")[0]?.getAttribute("href")).toBe("/inbox?t=direct");
    expect(engine.call).toHaveBeenCalledTimes(2);
    await s.close();
  },
);

it("clears the choice when the app changes and offers only that app's direct chats", async () => {
  const s = mount();
  await s.render(<Picker saved={routine} />);
  expect(s.host.textContent).toContain("Nila · 42");
  await s.click("Slack");
  const output = () => s.host.find((n) => n.tagName === "OUTPUT")[0]?.textContent;
  expect(output()).toBe("");
  expect(s.host.textContent).toContain("Choose a linked Slack conversation");
  expect(s.host.textContent).not.toContain("Nila");
  expect(s.host.textContent).not.toContain("Thread ·");
  expect(s.host.textContent).not.toContain("Channel ·");
  await s.click("Asha · D0SYNTH");
  expect(output()).toBe("pinned");
  expect(s.host.textContent).toContain("Slack recipient");
  await s.click("WhatsApp");
  expect(output()).toBe("");
  expect(s.host.textContent).toContain("within 24 hours");
  await s.close();
});

it.each([
  ["slack", "Slack"],
  ["whatsapp", "WhatsApp"],
] as const)("names %s at every step of the review, in English and Hindi", async (app, name) => {
  const saved = { ...routine, telegram_reply: { ...destination, app } };
  const reviewed = { ...review, target: { ...review.target, destination: saved.telegram_reply } };
  for (const [language, open, send, sent] of [
    ["en", `Review ${name} reply`, `Send to ${name}`, `Sent to ${name}`],
    ["hi", `${name} पर भेजने से पहले जवाब देखें`, `${name} पर भेजें`, `${name} पर भेज दिया गया`],
  ] as const) {
    prefs.set((p) => ({ ...p, language }));
    engine.call.mockReset();
    engine.call.mockResolvedValueOnce(reviewed).mockResolvedValueOnce({ state: "sent", message_id: "m" });
    const s = mount();
    await s.render(<RoutineReply r={saved} runId="run" />);
    await s.click(open);
    expect(s.host.textContent).not.toContain("Telegram");
    await s.click(send);
    expect(engine.call).toHaveBeenLastCalledWith("routines.send_reply", reviewed);
    expect(s.host.textContent).toContain(sent);
    await s.close();
  }
});
