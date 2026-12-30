import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Recording, Step2 } from "@/contracts";
import { TeachTask } from "@/features/chat/teach-task";
import { stepLines } from "@/features/chat/teach-task-lesson";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  writes: vi.fn(),
  ask: vi.fn(),
  fail: false,
  owner: true,
  host: true,
  workspace: "ws",
  server: "local",
  browser: true,
  lesson: null as { id: string } | null,
  reads: vi.fn(),
  retry: vi.fn(),
  steps: [] as Step2[],
  recordings: [] as Recording[],
  may: (() => true) as (op: string) => boolean,
  fields: new Map<string, (e: { target: { value: string } }) => void>(),
}));

vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: fixture.server }),
  useWorkspace: () => ({ id: fixture.workspace, name: "Sample studio" }),
  useHasAll: () => fixture.browser,
  useOp: (op: string, input: unknown) => {
    if (op === "people.me") return { data: { host_owner: fixture.host && fixture.owner } };
    if (op === "skills.teaching_session") return { data: fixture.lesson, refetch: fixture.retry };
    fixture.reads(op, input);
    return { data: fixture.recordings, refetch: fixture.retry };
  },
  useAction: (op: string) => ({
    isPending: false,
    reset: vi.fn(),
    mutate: (
      input: unknown,
      o: { onSuccess: (r: { id: string } | Step2[]) => void; onSettled?: () => void },
    ) => {
      if (op === "browser.steps") {
        fixture.reads(op, input);
        o.onSuccess(fixture.steps);
        return;
      }
      fixture.writes(op, input);
      if (!fixture.fail) o.onSuccess({ id: "made" });
      o.onSettled?.();
    },
  }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner, useMay: (op: string) => fixture.may(op) }));
vi.mock("@/shell/router", () => ({ go: vi.fn() }));
vi.mock("@/shell/panel", () => ({ closePanel: vi.fn() }));
vi.mock("@/features/agents/skill-teaching", () => ({
  teachingOps: [],
  TeachingDialog: ({ opened }: { opened: string }) => <div>Teaching chat {opened}</div>,
}));
vi.mock("@/features/agents/skills", () => ({ SkillWindow: () => null }));
vi.mock("@/kit", () => {
  const field = (props: { placeholder: string; onChange: (e: { target: { value: string } }) => void }) => {
    fixture.fields.set(props.placeholder, props.onChange);
    return <input />;
  };
  return {
    Input: field,
    Textarea: field,
    full: () => "Sample date",
    Checkbox: ({ label }: { label: string }) => <span>{label}</span>,
    Select: (p: { options: { value: string; label: string }[]; onChange: (v: string) => void }) => (
      <div>
        {p.options.map(({ value, label }) => (
          <button key={value} onClick={() => p.onChange(value)}>
            {label}
          </button>
        ))}
      </div>
    ),
    Load: (p: { query: { data: unknown[] }; empty?: ReactNode; children: (data: unknown[]) => ReactNode }) =>
      p.query.data.length || !p.empty ? p.children(p.query.data) : p.empty,
    Field: ({ label, children }: { label: string; children: ReactNode }) => (
      <label>
        {label}
        {children}
      </label>
    ),
    Button: (p: { children: ReactNode; disabled?: boolean; onClick: () => void }) => (
      <button disabled={p.disabled} onClick={p.onClick}>
        {p.children}
      </button>
    ),
    Dialog: (p: {
      title: string;
      children: ReactNode;
      actions: ReactNode;
      onOpenChange: (open: boolean) => void;
    }) => (
      <section>
        {p.title}
        {p.children}
        {p.actions}
        <button onClick={() => p.onOpenChange(false)}>Close</button>
      </section>
    ),
    confirm: fixture.ask,
  };
});

let root: Root;
let host: Element;
const steps = "Read what was asked\nCheck the price list\nWrite the reply";
const adapt = vi.fn();
const close = vi.fn();
const render = () => act(async () => root.render(<TeachTask adapt={adapt} close={close} />));
const button = (label: string) =>
  host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0] as Element;
async function click(label: string) {
  if (!button(label)) throw new Error(label);
  await act(async () => void dispatch(host, button(label), "click"));
}
async function type(placeholder: string, value: string) {
  await act(async () => fixture.fields.get(placeholder)!({ target: { value } }));
}
async function fill() {
  await type("Answer a new enquiry", "Quote a banner order");
  await type("Draft a clear reply with the price and the next step.", "Reply with a quote");
  await type("A made-up customer asks the price of ten printed banners.", "@Asha asks for ten banners");
  await type(steps, "1. Read it\n- Check prices\n");
}

beforeEach(async () => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.writes.mockReset();
  fixture.ask.mockReset();
  fixture.fields.clear();
  fixture.fail = false;
  fixture.owner = true;
  fixture.host = true;
  fixture.workspace = "ws";
  fixture.server = "local";
  fixture.browser = true;
  fixture.lesson = null;
  fixture.reads.mockReset();
  fixture.retry.mockReset();
  fixture.steps = [];
  fixture.recordings = [];
  fixture.may = () => true;
  adapt.mockReset();
  close.mockReset();
  await render();
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

it("keeps one step per line without repeating typed numbering", () => {
  expect(stepLines(" 1. Open\n\n2) Check\n• Reply\n-\n1.5 litres\n-5 degrees\n3 copies")).toEqual([
    "Open",
    "Check",
    "Reply",
    "1.5 litres",
    "-5 degrees",
    "3 copies",
  ]);
});

it("writes nothing until the exact lesson is reviewed and a choice is made", async () => {
  await click("Review lesson");
  expect(host.textContent).not.toContain("Review task lesson");
  await fill();
  await click("Review lesson");
  expect(host.textContent).toContain("Review task lesson");
  expect(host.textContent).toContain("1. Read it\n2. Check prices");
  expect(host.textContent).toContain("Usual approvals still apply.");
  expect(fixture.writes).not.toHaveBeenCalled();
  await click("Propose a skill");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith("skills.propose_lesson", {
    name: "Quote a banner order",
    description: "Reply with a quote",
    body: expect.stringContaining("Example\n@Asha asks for ten banners"),
  });
  expect(button("Propose a skill")).toBeUndefined();
  expect(button("Review skill")).toBeDefined();
});

it("saves a manual workflow draft under one origin across a retry", async () => {
  await fill();
  await click("Review lesson");
  fixture.fail = true;
  await click("Save workflow draft");
  fixture.fail = false;
  await click("Save workflow draft");
  const [first, second] = fixture.writes.mock.calls.map((c) => c[1]);
  expect(first.origin).toMatch(/^browser-lesson:[0-9a-f]{32}$/);
  expect(second.origin).toBe(first.origin);
  expect(second.definition.nodes[0].config).toEqual({ on: "manual" });
  expect(fixture.writes.mock.calls.every((c) => c[0] === "workflows.save")).toBe(true);
  expect(button("Open workflow")).toBeDefined();
});

it("puts a request in the chat draft without mentions and sends nothing", async () => {
  await fill();
  await click("Review lesson");
  await click("Adapt in chat");
  expect(adapt).toHaveBeenCalledExactlyOnceWith(expect.stringContaining("＠Asha"));
  expect(adapt.mock.calls[0]![0]).not.toContain("@");
  expect(fixture.writes).not.toHaveBeenCalled();
});

it("offers only the choices this person may use", async () => {
  fixture.may = (op) => op === "messages.send";
  await fill();
  await click("Review lesson");
  expect(button("Propose a skill")).toBeUndefined();
  expect(button("Save workflow draft")).toBeUndefined();
  expect(button("Adapt in chat")).toBeDefined();
});

it("blocks templates and too many steps", async () => {
  await fill();
  await type("Draft a clear reply with the price and the next step.", "Use {{ trigger.name }}");
  await click("Review lesson");
  expect(host.textContent).toContain("without template expressions");
  await type("Draft a clear reply with the price and the next step.", "Reply");
  await type(steps, "Step\n".repeat(41));
  await click("Review lesson");
  expect(host.textContent).toContain("Use no more than 40 steps.");
  expect(host.textContent).not.toContain("Review task lesson");
});

it("asks before typed words are lost, and not when nothing was typed", async () => {
  await click("Close");
  expect(fixture.ask).not.toHaveBeenCalled();
  expect(close).toHaveBeenCalledOnce();
  close.mockReset();
  await fill();
  fixture.ask.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await click("Close");
  expect(close).not.toHaveBeenCalled();
  await click("Close");
  expect(close).toHaveBeenCalledOnce();
});

const recordingUrl = "https://fictional:password@demo.invalid/private?token=synthetic#hidden";
const recordingLabel = "demo.invalid · Sample date · 3 steps";
function setRecording() {
  fixture.steps = ["open", "type", "pay"].map((action, id) => ({
    id,
    at: 1000 + id,
    actor: "owner",
    tab_id: "tab-example",
    url: recordingUrl,
    action: { op: `browser.${action}`, input: { text: "PRIVATE", target: { name: "Hidden label" } } },
  }));
  fixture.recordings = [
    {
      tab: "tab-example",
      title: "Private page title",
      first_url: recordingUrl,
      url: recordingUrl,
      first_at: 1000,
      last_at: 1002,
      steps: 3,
      consequential: 1,
      by: ["owner"],
    },
  ];
}

async function reviewRecording() {
  setRecording();
  expect(fixture.reads).not.toHaveBeenCalled();
  await click("Use a browser recording");
  expect(fixture.reads).toHaveBeenCalledWith("browser.recordings", {});
  await click(recordingLabel);
  await click("Use these steps");
  expect(fixture.reads).toHaveBeenCalledWith("browser.steps", { tab: "tab-example" });
  await type("Check new job openings", "Check illustration listings");
  await type("Shortlist suitable roles and explain why each fits.", "Find illustration roles");
  expect(button("Review lesson").attributes.has("disabled")).toBe(true);
  await type("Describe the target or purpose", "Open the fictional jobs site");
  await type("Field purpose only, such as job title", "Enter a job title");
  await click("Review lesson");
  expect(host.textContent).toContain("Review browser lesson");
  expect(host.textContent).toContain("Stop for review");
  expect(host.textContent).not.toMatch(
    /demo\.invalid|PRIVATE|Private page title|token=|password|Hidden label/,
  );
  expect(fixture.writes).not.toHaveBeenCalled();
  expect(button("Save workflow draft")).toBeUndefined();
}

it("proposes only the reviewed browser lesson and leaves acceptance for skill review", async () => {
  await reviewRecording();
  await click("Propose a skill");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith("skills.propose_lesson", {
    name: "Check illustration listings",
    description: "Find illustration roles",
    body: expect.stringContaining("2. Fill a field — Enter a job title\n3. Stop for review"),
  });
  expect(button("Review skill")).toBeDefined();
});

it("hands the reviewed browser lesson to this chat draft without writes or recorded values", async () => {
  await reviewRecording();
  await click("Adapt in chat");
  expect(adapt).toHaveBeenCalledExactlyOnceWith(
    expect.stringContaining("1. Open the site — Open the fictional jobs site"),
  );
  expect(adapt.mock.calls[0]![0]).not.toMatch(
    /demo\.invalid|PRIVATE|Private page title|token=|password|Hidden label/,
  );
  expect(fixture.writes).not.toHaveBeenCalled();
});

it("refreshes a stale recording selection and keeps the typed lesson when returning", async () => {
  setRecording();
  await fill();
  fixture.steps[0]!.tab_id = "old-tab";
  await click("Use a browser recording");
  await click(recordingLabel);
  await click("Use these steps");
  expect(host.textContent).toContain("This recording has changed.");
  expect(button("Use these steps")).toBeUndefined();
  expect(fixture.retry).toHaveBeenCalledTimes(2);
  setRecording();
  await click(recordingLabel);
  await click("Use these steps");
  await click("Close");
  await click("Review lesson");
  expect(host.textContent).toContain("Quote a banner order");
  expect(fixture.writes).not.toHaveBeenCalled();
});

it.each(["server", "workspace", "access"])("drops a reviewed lesson after a change of %s", async (what) => {
  await reviewRecording();
  if (what === "access") fixture.owner = false;
  else if (what === "server") fixture.server = "other";
  else fixture.workspace = "other";
  await render();
  fixture.server = "local";
  fixture.workspace = "ws";
  fixture.owner = true;
  await render();
  expect(host.textContent).toContain("Task interrupted");
  expect(host.textContent).not.toContain("Find illustration roles");
  expect(button("Adapt in chat")).toBeUndefined();
  expect(fixture.writes).not.toHaveBeenCalled();
  expect(adapt).not.toHaveBeenCalled();
});

it("shows the picker in Hindi only for an owner with recording support", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  fixture.owner = false;
  await render();
  expect(button("ब्राउज़र की रिकॉर्डिंग इस्तेमाल करें")).toBeUndefined();
  fixture.owner = true;
  fixture.browser = false;
  await render();
  expect(button("ब्राउज़र की रिकॉर्डिंग इस्तेमाल करें")).toBeUndefined();
  fixture.browser = true;
  fixture.host = false;
  await render();
  expect(button("ब्राउज़र में काम करके दिखाएँ")).toBeUndefined();
  fixture.host = true;
  await render();
  expect(button("ब्राउज़र में काम करके दिखाएँ")).toBeDefined();
  await click("ब्राउज़र की रिकॉर्डिंग इस्तेमाल करें");
  expect(host.textContent).toContain("इस वर्कस्पेस में ब्राउज़र की कोई रिकॉर्डिंग नहीं है।");
});

it("offers the sample page only to owners with draft support, without reading any recordings", async () => {
  fixture.owner = false;
  await render();
  expect(button("Start demonstration")).toBeUndefined();
  expect(button("Rehearse a stock check")).toBeUndefined();
  fixture.owner = true;
  fixture.browser = false;
  await render();
  expect(host.textContent).toContain("Draft skills are unavailable here.");
  expect(button("Start demonstration")).toBeUndefined();
  fixture.browser = true;
  fixture.may = (op) => op !== "skills.propose_lesson";
  await render();
  expect(button("Start demonstration")).toBeUndefined();
  expect(fixture.reads).not.toHaveBeenCalled();
});

it("losing owner access interrupts capture permanently even when access returns", async () => {
  await click("Start demonstration");
  await click("Open order 104");
  expect(host.textContent).toContain("1 of 3 steps");
  fixture.owner = false;
  await render();
  fixture.owner = true;
  await render();
  expect(host.textContent).toContain("Stock check interrupted");
  expect(host.textContent).not.toContain("1 of 3 steps");
  await click("Back to chat");
  expect(close).toHaveBeenCalledOnce();
  expect(fixture.reads).not.toHaveBeenCalled();
  expect(fixture.writes).not.toHaveBeenCalled();
  expect(adapt).not.toHaveBeenCalled();
});

const teacher = { id: "press", workspace_id: "ws", updated_at: 15, name: "Print helper" } as Agent;
const withTeacher = (conversationId = "source", agent = teacher) =>
  act(async () =>
    root.render(<TeachTask teacher={{ agent, conversationId }} adapt={adapt} close={close} />),
  );

it("sends only the corrected review to the selected assistant on request and keeps it after a failure", async () => {
  await withTeacher();
  await reviewRecording();
  await click("Edit steps");
  await type("Field purpose only, such as job title", "Ask which job title to check");
  await click("Review lesson");
  expect(fixture.writes).not.toHaveBeenCalled();
  expect(host.textContent).toContain("Print helper (agent)");
  fixture.fail = true;
  await click("Ask for a skill draft");
  expect(host.textContent).toContain("Ask which job title to check");
  fixture.fail = false;
  await click("Ask for a skill draft");
  expect(host.textContent).toContain("Teaching chat made");
  expect(fixture.writes).toHaveBeenCalledTimes(2);
  for (const [op, input] of fixture.writes.mock.calls) {
    expect(op).toBe("skills.draft_lesson");
    expect(input).toEqual({
      agent_id: "press",
      agent_updated_at: 15,
      conversation_id: "source",
      name: "Check illustration listings",
      body: expect.stringContaining("2. Fill a field — Ask which job title to check"),
      hindi: false,
    });
    expect(JSON.stringify(input)).not.toMatch(/PRIVATE|Hidden label|demo.invalid|Enter a job title/);
  }
  expect(adapt).not.toHaveBeenCalled();
});

it("does not attach reviewed steps to a different chat or an unfinished lesson", async () => {
  await withTeacher();
  await reviewRecording();
  fixture.lesson = { id: "earlier" };
  await withTeacher();
  expect(button("Ask for a skill draft")).toBeUndefined();
  await click("Resume teaching");
  expect(host.textContent).toContain("Teaching chat earlier");
  await withTeacher("another");
  await withTeacher();
  expect(host.textContent).toContain("Task interrupted");
  expect(host.textContent).not.toContain("Teaching chat earlier");
  expect(fixture.writes).not.toHaveBeenCalled();
});

it("offers the Hindi draft request only with permission", async () => {
  await withTeacher();
  await reviewRecording();
  prefs.set((p) => ({ ...p, language: "hi" }));
  fixture.may = (op) => op !== "skills.draft_lesson";
  await withTeacher();
  expect(button("कौशल का मसौदा माँगें")).toBeUndefined();
  fixture.may = () => true;
  await withTeacher();
  await click("कौशल का मसौदा माँगें");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith(
    "skills.draft_lesson",
    expect.objectContaining({ hindi: true, body: expect.stringContaining("फ़ील्ड भरें") }),
  );
});

it("requires a fresh review after the selected agent changes", async () => {
  await withTeacher();
  await reviewRecording();
  await withTeacher("source", { ...teacher, updated_at: 16 });
  expect(host.textContent).toContain("The agent changed.");
  expect(button("Ask for a skill draft")).toBeUndefined();
  await click("Edit steps");
  await click("Review lesson");
  await click("Ask for a skill draft");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith(
    "skills.draft_lesson",
    expect.objectContaining({ agent_updated_at: 16 }),
  );
});
