import { act, type ReactNode, useState } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { RoutineLog, RoutineRow, RoutineScriptReview } from "@/contracts";
import { EditRoutine } from "@/features/routines/edit";
import RoutinePanel from "@/features/routines/routine-panel";
import { CheckScriptReview } from "@/features/routines/script-review";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const engine = vi.hoisted(() => ({
  owner: true,
  supported: true,
  workspace: "ws_garden",
  act: vi.fn(),
  query: vi.fn(),
  read: vi.fn((_op: string, _input: Record<string, unknown>): object => ({})),
}));
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQuery: engine.query,
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useEngine: () => null,
  useHas: (op: string) => op === "files.list",
  useHasAll: () => engine.supported,
  useOperations: () => ({}),
  useWorkspace: () => ({ id: engine.workspace, timezone: "UTC" }),
  useOp: engine.read,
  useAction: (op: string) => {
    const [error, setError] = useState<unknown>();
    return {
      async mutateAsync(input: unknown) {
        setError(undefined);
        try {
          return await engine.act(op, input);
        } catch (failure) {
          setError(failure);
          throw failure;
        }
      },
      error,
      reset: () => setError(undefined),
    };
  },
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => engine.owner,
  useMay: () => false,
  useCan: () => (op: string) => op === "conversations.get" || op === "messages.list" || op === "agents.list",
}));
vi.mock("@/shell/panel", () => ({
  Panel: ({ children }: { children: ReactNode }) => children,
  closePanel: () => {},
}));
vi.mock("@/features/workflows/names", () => ({
  useNames: () => ({ team: [], workflows: [], agent: () => "Mira" }),
}));
vi.mock("@/features/workflows/schedule", async (original) => ({
  ...(await original<typeof import("@/features/workflows/schedule")>()),
  ScheduleEditor: () => null,
}));
vi.mock("@/features/routines/check-dates", () => ({ CheckDates: () => null }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Switch: ({ onChange }: { onChange: (value: boolean) => void }) => (
    <button onClick={() => onChange(true)}>Look first</button>
  ),
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) =>
    options.map((option) => (
      <button key={option.value} onClick={() => onChange(option.value)}>
        {option.label}
      </button>
    )),
}));

const paused: RoutineRow = {
  id: "rtn_garden",
  workspace_id: "ws_garden",
  title: "Count seedlings",
  state: "paused",
  failures: 0,
  schedule: { every: "1h" },
  when: "Every hour",
  do: { prompt: "Count seedlings" },
  hash: "routine-content",
  revision: "revision-a",
  created_at: 1,
  updated_at: 2,
  waits: [],
  reads: ["Count seedlings every hour."],
  check: { script: { path: "Scripts/check.js" }, only_if: "changed" },
};
const source = "  // <script>outside text</script>\nreturn { wake: false };\n";
const first: RoutineScriptReview = {
  path: "Scripts/check.js",
  revision: paused.revision,
  text: source,
  sha256: "file-a",
  state: "unreviewed",
  reads: [],
};

const initialPrefs = prefs.get();
afterEach(() => {
  prefs.set(initialPrefs);
  Object.assign(engine, { owner: true, supported: true, workspace: "ws_garden" });
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

async function mount() {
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
  vi.stubGlobal("getComputedStyle", () => ({ lineHeight: "16px" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const button = (label: string) =>
    host.find((node) => node.tagName === "BUTTON" && node.textContent === label)[0];
  return {
    host,
    button,
    render: (child: ReactNode) => act(async () => root.render(<TipProvider>{child}</TipProvider>)),
    click: async (label: string) => {
      const target = button(label);
      expect(target, label).toBeDefined();
      await act(async () => void dispatch(host, target!, "click", { button: 0 }));
    },
    close: () => act(() => root.unmount()),
  };
}

it("chooses a workspace JavaScript file and saves the new routine paused", async () => {
  engine.read.mockImplementation((op, input) => ({
    data:
      op === "files.list"
        ? input.path
          ? [
              { kind: "file", name: "check.js", path: "Scripts/check.js" },
              { kind: "file", name: "readme.md", path: "Scripts/readme.md" },
            ]
          : [{ kind: "folder", name: "Scripts", path: "Scripts" }]
        : [],
  }));
  const screen = await mount();
  await screen.render(
    <EditRoutine
      followUp={{ prompt: "Count seedlings", conversation_id: "chat-garden" }}
      start={paused.schedule}
      onSaved={() => {}}
      onClose={() => {}}
    />,
  );
  await screen.click("Look first");
  await screen.click("Check script");
  await screen.click("Browse workspace");
  await screen.click("Scripts/");
  expect(screen.button("readme.md")).toBeUndefined();
  await screen.click("check.js");
  expect(screen.button("It is different from last time")).toBeUndefined();
  await screen.click("Save paused");
  expect(engine.act).toHaveBeenCalledExactlyOnceWith(
    "routines.save",
    expect.objectContaining({ paused: true, check: paused.check }),
  );
  await screen.close();
});

it("shows the exact source before approving its revision and hash, then switches on separately", async () => {
  let current = first;
  const refetch = vi.fn(async () => ({ data: current }));
  engine.query.mockImplementation(() => ({ data: current, refetch }));
  engine.act.mockImplementation(async (name) => {
    if (name === "routines.script_approve") current = { ...first, state: "approved" };
  });
  const screen = await mount();
  const review = <CheckScriptReview r={paused} refresh={async () => {}} />;
  await screen.render(review);
  expect(screen.button("Approve this script")).toBeUndefined();
  expect(screen.button("Resume")).toBeUndefined();
  await screen.click("Read check script");
  expect(refetch).toHaveBeenCalledOnce();
  expect(screen.host.find((node) => node.tagName === "CODE")[0]?.textContent).toBe(source);
  expect(screen.host.find((node) => node.tagName === "SCRIPT")).toEqual([]);
  expect(screen.host.textContent).toContain("The script receives the scheduled time and time zone.");
  expect(engine.act).not.toHaveBeenCalled();
  await screen.click("Approve this script");
  expect(engine.act).toHaveBeenCalledExactlyOnceWith("routines.script_approve", {
    id: paused.id,
    expected: first.revision,
    sha256: first.sha256,
  });
  await screen.render(<CheckScriptReview r={paused} refresh={async () => {}} />);
  await screen.click("Resume");
  expect(screen.host.textContent).toContain(paused.reads[0]);
  expect(screen.host.textContent).toContain("Reports in · A separate conversation for each run");
  await screen.click("Switch it on");
  expect(engine.act).toHaveBeenLastCalledWith("routines.resume", {
    id: paused.id,
    expected: paused.revision,
    hash: paused.hash,
    read: true,
  });
  await screen.click("Withdraw script approval");
  expect(engine.act).toHaveBeenLastCalledWith("routines.script_withdraw", {
    id: paused.id,
    expected: paused.revision,
  });
  await screen.close();
});

it("checks the report chat again while the script activation review is open", async () => {
  const r = { ...paused, do: { prompt: "Count seedlings", conversation_id: "chat-garden" } };
  engine.query.mockReturnValue({ data: { ...first, state: "approved" } });
  const data = {
    id: "chat-garden",
    title: "Nursery orders",
    workspace_id: engine.workspace,
    origin: "owner",
  };
  engine.read.mockReturnValue({ data: { ...data, id: "chat-other" }, isFetchedAfterMount: true });
  const screen = await mount();
  const draw = () => screen.render(<CheckScriptReview r={r} refresh={async () => {}} />);
  await draw();
  expect(screen.button("Resume")).toBeUndefined();
  expect(screen.host.textContent).toContain("Conversation unavailable");
  const refetch = vi.fn();
  engine.read.mockReturnValue({ data, isFetchedAfterMount: false, refetch });
  await draw();
  expect(refetch).toHaveBeenCalledOnce();
  expect(screen.button("Resume")).toBeUndefined();
  expect(screen.host.textContent).not.toContain(data.title);
  engine.read.mockReturnValue({ data, isFetchedAfterMount: true });
  await draw();
  await screen.click("Resume");
  expect(screen.host.textContent).toContain("Reports in · Nursery orders");
  prefs.set({ ...initialPrefs, language: "hi" });
  await draw();
  expect(screen.host.textContent).toContain("कहाँ बताता है · Nursery orders");
  engine.read.mockReturnValue({ data, isFetchedAfterMount: true, error: { message: "Access revoked" } });
  await draw();
  expect(screen.host.textContent).toContain("बातचीत उपलब्ध नहीं है");
  expect(screen.host.textContent).not.toContain(data.title);
  await screen.click("चालू करें");
  expect(engine.act).not.toHaveBeenCalled();
  await screen.close();
});

it.each([null, "chat-main"])(
  "blocks stale group approval while reviewing a report under %s",
  async (channel_id) => {
    const r = {
      ...paused,
      do: { prompt: "Count seedlings", conversation_id: "chat-garden", agent_id: "agt_mira" },
    };
    const mira = { id: "agt_mira", name: "Mira", state: "active", workspace_id: engine.workspace };
    const lead = { ...mira, id: "agt_lead", name: "Chausar", lead: true };
    const chat = {
      id: r.do.conversation_id,
      title: "Seedling orders",
      workspace_id: engine.workspace,
      origin: "owner",
      kind: "group",
      channel_id,
      channel_state: channel_id ? "open" : null,
      state: "open",
      agent_ids: [lead.id, mira.id],
    };
    engine.query.mockReturnValue({ data: { ...first, state: "approved" }, refetch: vi.fn() });
    const screen = await mount();
    const draw = async (changes: object = {}, roster: object = {}) => {
      engine.read.mockImplementation((op) =>
        op === "agents.list"
          ? { data: [mira, lead], isFetchedAfterMount: true, ...roster }
          : { data: { ...chat, ...changes }, isFetchedAfterMount: true },
      );
      await screen.render(<CheckScriptReview r={r} refresh={async () => {}} />);
    };
    await draw({ agent_ids: [lead.id] });
    expect(screen.button("Resume")).toBeUndefined();
    await draw();
    await screen.click("Resume");
    expect(screen.host.textContent).toContain(chat.title);
    for (const change of [
      { agent_ids: [lead.id] },
      { state: "archived" },
      { agent_access: "view" },
      { agent_access: "none" },
      ...(channel_id ? [{ channel_state: "archived" }] : []),
    ]) {
      await draw(change);
      expect(screen.host.textContent).toContain("Conversation unavailable");
      expect(screen.host.textContent).not.toContain(chat.title);
      await screen.click("Switch it on");
    }
    for (const roster of [
      { error: { message: "Access revoked" } },
      { data: [lead] },
      { data: [{ ...lead, name: mira.id }] },
      { data: [{ ...mira, state: "archived" }] },
      { data: [{ ...mira, workspace_id: "ws_other" }] },
    ]) {
      await draw({}, roster);
      expect(screen.host.textContent).toContain("Conversation unavailable");
      await screen.click("Switch it on");
    }
    expect(engine.act).not.toHaveBeenCalled();
    await draw();
    await screen.click("Switch it on");
    expect(engine.act).toHaveBeenCalledExactlyOnceWith("routines.resume", {
      id: r.id,
      expected: r.revision,
      hash: r.hash,
      read: true,
    });
    await screen.close();
  },
);

it("disables resume for a plain schedule when the agent has left its team chat", async () => {
  const r = {
    ...paused,
    check: null,
    do: { prompt: "Count seedlings", conversation_id: "chat-garden", agent_id: "agt_mira" },
  };
  const chat = {
    id: "chat-garden",
    workspace_id: engine.workspace,
    title: "Nursery",
    kind: "group",
    agent_ids: ["agt_lead"],
    state: "open",
    origin: "owner",
  };
  engine.read.mockImplementation((op) => {
    if (op === "routines.get") return { data: r };
    if (op === "conversations.get") return { data: chat, isFetchedAfterMount: true };
    if (op === "agents.list")
      return {
        data: [{ id: "agt_mira", workspace_id: engine.workspace, state: "active" }],
        isFetchedAfterMount: true,
      };
    return { data: [] };
  });
  const screen = await mount();
  await screen.render(<RoutinePanel id={r.id} />);
  expect(screen.host.textContent).toContain("Conversation unavailable");
  expect(screen.host.textContent).not.toContain(chat.title);
  expect(screen.button("Resume")?.attributes.has("disabled")).toBe(true);
  await screen.click("Resume");
  expect(engine.act).not.toHaveBeenCalled();
  await screen.close();
});

it("uses the workspace lead for an unassigned group, and only groups require membership", async () => {
  const mira = { id: "agt_mira", name: "Mira", state: "active", workspace_id: engine.workspace };
  const lead = { ...mira, id: "agt_lead", name: "Chausar", lead: true };
  engine.query.mockReturnValue({ data: { ...first, state: "approved" } });
  const screen = await mount();
  const draw = async (kind: string, agent_ids: string[], agent_id?: string) => {
    const chat = {
      id: "chat-garden",
      workspace_id: engine.workspace,
      title: "Orders",
      origin: "owner",
      state: "open",
      kind,
      agent_ids,
    };
    engine.read.mockImplementation((op) => ({
      data: op === "agents.list" ? [mira, lead] : chat,
      isFetchedAfterMount: true,
    }));
    const r = { ...paused, do: { prompt: "Count seedlings", conversation_id: chat.id, agent_id } };
    await screen.render(<CheckScriptReview r={r} refresh={async () => {}} />);
  };
  await draw("group", [mira.id]);
  expect(screen.button("Resume")).toBeUndefined();
  await draw("group", [mira.id, lead.id]);
  expect(screen.button("Resume")).toBeDefined();
  await draw("group", [mira.id], mira.id);
  expect(screen.button("Resume")).toBeDefined();
  await draw("direct", [lead.id], mira.id);
  expect(screen.button("Resume")).toBeDefined();
  await screen.close();
});

it("requires a new read after a file change and hides review after access is lost", async () => {
  let current = first;
  let error: { message: string } | undefined;
  engine.query.mockImplementation(() => ({ data: current, error, refetch: async () => ({ data: current }) }));
  const screen = await mount();
  const draw = () => screen.render(<CheckScriptReview r={paused} refresh={async () => {}} />);
  await draw();
  await screen.click("Read check script");
  current = { ...first, text: "return { wake: true };", sha256: "file-b", state: "changed" };
  await draw();
  expect(screen.host.textContent).toContain("The routine or file changed. Review the latest version.");
  expect(screen.button("Approve this script")).toBeUndefined();
  expect(screen.button("Resume")).toBeUndefined();
  await screen.click("Review again");
  expect(screen.host.find((node) => node.tagName === "CODE")[0]?.textContent).toBe(current.text);
  error = { message: "Access revoked" };
  await draw();
  expect(screen.host.textContent).toContain("Access revoked");
  expect(screen.button("Approve this script")).toBeUndefined();
  expect(screen.host.find((node) => node.tagName === "CODE")).toEqual([]);
  engine.query.mockClear();
  engine.owner = false;
  await draw();
  expect(screen.host.textContent).toBe("");
  expect(engine.query).not.toHaveBeenCalled();
  expect(engine.act).not.toHaveBeenCalled();
  await screen.close();
});

it("never approves newer file contents after the engine rejects the version on screen", async () => {
  let current = first;
  engine.query.mockImplementation(() => ({ data: current, refetch: async () => ({ data: current }) }));
  engine.act.mockImplementation(async () => {
    current = { ...first, sha256: "file-new", text: "return { wake: true };" };
    throw { message: "The file changed during review.", recovery: "Read it again." };
  });
  const screen = await mount();
  await screen.render(<CheckScriptReview r={paused} refresh={async () => {}} />);
  await screen.click("Read check script");
  await screen.click("Approve this script");
  expect(screen.host.textContent).toContain("The file changed during review.");
  expect(screen.host.textContent).toContain("Read it again.");
  expect(screen.button("Approve this script")).toBeUndefined();
  expect(screen.button("Resume")).toBeUndefined();
  expect(engine.act).toHaveBeenCalledExactlyOnceWith("routines.script_approve", {
    id: paused.id,
    expected: first.revision,
    sha256: first.sha256,
  });
  await screen.click("Read check script");
  expect(screen.host.find((node) => node.tagName === "CODE")[0]?.textContent).toBe(current.text);
  await screen.close();
});

it("shows a skipped check and an earlier error in routine history", () => {
  engine.owner = false;
  const quiet: RoutineLog = {
    id: 2,
    routine_id: paused.id,
    at: 2,
    due_at: 2,
    outcome: "quiet",
    source: "schedule",
  };
  const failed: RoutineLog = {
    ...quiet,
    id: 1,
    outcome: "failed",
    note: "The script could not be read.",
    recovery: "Choose another file.",
  };
  engine.read.mockImplementation((op) => ({
    data:
      op === "routines.get" ? { ...paused, last: quiet } : op === "routines.history" ? [quiet, failed] : [],
  }));
  const render = () => renderToStaticMarkup(<RoutinePanel id={paused.id} />);
  const html = render();
  expect(html).toContain("Last time, the check did not start the routine.");
  expect(html).toContain("Skipped by the check");
  expect(html).toContain(failed.note);
  expect(html).toContain(failed.recovery);
  prefs.set({ ...initialPrefs, language: "hi" });
  expect(render()).toContain("जाँच के बाद छोड़ा गया");
});
