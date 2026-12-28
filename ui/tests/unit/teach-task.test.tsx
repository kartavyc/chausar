import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { TeachTask } from "@/features/chat/teach-task";
import { stepLines } from "@/features/chat/teach-task-lesson";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  writes: vi.fn(),
  ask: vi.fn(),
  fail: false,
  may: (() => true) as (op: string) => boolean,
  fields: new Map<string, (e: { target: { value: string } }) => void>(),
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "ws", name: "Sample studio" }),
  useAction: (op: string) => ({
    isPending: false,
    mutate: (input: unknown, o: { onSuccess: (r: { id: string }) => void; onSettled: () => void }) => {
      fixture.writes(op, input);
      if (!fixture.fail) o.onSuccess({ id: "made" });
      o.onSettled();
    },
  }),
}));
vi.mock("@/shell/role", () => ({ useMay: (op: string) => fixture.may(op) }));
vi.mock("@/shell/router", () => ({ go: vi.fn() }));
vi.mock("@/shell/panel", () => ({ closePanel: vi.fn() }));
vi.mock("@/features/agents/skills", () => ({ SkillWindow: () => null }));
vi.mock("@/kit", () => {
  const field = (props: { placeholder: string; onChange: (e: { target: { value: string } }) => void }) => {
    fixture.fields.set(props.placeholder, props.onChange);
    return <input />;
  };
  return {
    Input: field,
    Textarea: field,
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
  fixture.may = () => true;
  adapt.mockReset();
  close.mockReset();
  await act(async () => root.render(<TeachTask adapt={adapt} close={close} />));
});
afterEach(async () => {
  await act(async () => root.unmount());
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
