import { notifyManager, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Me, Scratchpad as Pad } from "@/contracts";
import { EngineError } from "@/engine";
import { ScratchpadButton } from "@/features/work/scratchpad";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  workspace: "work-a",
  online: true,
  reader: undefined as Me | undefined,
  pad: undefined as Pad | undefined,
  input: undefined as ComponentProps<"textarea"> | undefined,
  read: vi.fn(),
  save: vi.fn(),
}));

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: state.workspace, name: state.workspace }),
  useStatus: () => ({ state: state.online ? "online" : "connecting" }),
  useOp: () => ({ data: state.reader }),
  useHas: () => true,
  useEngine: () => ({ call: state.read }),
  useCall: () => state.save,
}));
vi.mock("@/kit", () => ({
  Button: ({
    busy,
    kind: _kind,
    size: _size,
    ...props
  }: ComponentProps<"button"> & {
    busy?: boolean;
    kind?: string;
    size?: string;
  }) => <button {...props} disabled={busy || props.disabled} />,
  Dialog: ({
    children,
    about,
    title,
    actions,
  }: {
    children: ReactNode;
    about: ReactNode;
    title: string;
    actions: ReactNode;
  }) => (
    <section aria-label={title} role="dialog">
      {about}
      {children}
      {actions}
    </section>
  ),
  Field: ({ children }: { children: ReactNode }) => children,
  Textarea: (props: ComponentProps<"textarea">) => {
    state.input = props;
    return <textarea {...props} />;
  },
  ErrorNote: ({ error }: { error: EngineError }) => <p role="alert">{error.message}</p>,
  Waiting: () => null,
  confirm: () => Promise.resolve(true),
}));

let host: Element;
let root: Root;
let client: QueryClient;

async function render(scope: Pad["scope"]) {
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <ScratchpadButton scope={scope} />
      </QueryClientProvider>,
    ),
  );
}

async function click(name: string) {
  const button = host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
  await act(async () => void dispatch(host, button, "click", { button: 0 }));
}

async function type(text: string) {
  await act(async () => state.input?.onChange?.({ target: { value: text } } as never));
}

async function submit() {
  const form = host.find((el) => el.tagName === "FORM")[0]!;
  await act(async () => void dispatch(host, form, "submit"));
}

beforeEach(() => {
  const document = new Document();
  const window = { document, HTMLIFrameElement: class {} };
  document.defaultView = window;
  vi.stubGlobal("window", window);
  vi.stubGlobal("document", document);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  client = new QueryClient();
  notifyManager.setScheduler(queueMicrotask);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  state.workspace = "work-a";
  state.online = true;
  state.reader = { role: "member", device_id: "synthetic-member" };
  state.pad = undefined;
  state.input = undefined;
  state.read.mockReset().mockImplementation(async () => state.pad);
  state.save.mockReset();
});

afterEach(async () => {
  await act(async () => root.unmount());
  client.clear();
  notifyManager.setScheduler((callback) => setTimeout(callback, 0));
  vi.unstubAllGlobals();
});

test("a conflict keeps the typed text and requires reviewing the new revision", async () => {
  state.pad = { scope: "shared", text: "", revision: "first" };
  state.save.mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Changed" }));
  await render("shared");
  await click("Shared notes");
  await type("My changes");
  state.pad = { scope: "shared", text: "Teammate changes", revision: "second" };
  await submit();
  expect(state.save).toHaveBeenCalledWith(
    "tasks.save_scratchpad",
    { scope: "shared", text: "My changes", revision: "first" },
    expect.any(AbortSignal),
  );
  expect(state.input?.value).toBe("My changes");
  expect(host.textContent).toContain("Teammate changes");
  await submit();
  expect(state.save).toHaveBeenCalledTimes(1);
  await click("Keep my edits");
  expect(state.input?.value).toBe("My changes");
  state.save.mockImplementationOnce(async (_op, input: Pad) => {
    state.pad = { ...input, revision: "third" };
    return state.pad;
  });
  await submit();
  expect(state.save).toHaveBeenLastCalledWith(
    "tasks.save_scratchpad",
    { scope: "shared", text: "My changes", revision: "second" },
    expect.any(AbortSignal),
  );
  expect(host.textContent).toContain("Notes saved");
});

test("a pending save cannot submit twice or restore an editor after a workspace change", async () => {
  state.pad = { scope: "private", text: "First workspace only", revision: "first" };
  const receipt = Promise.withResolvers<Pad>();
  state.save.mockReturnValueOnce(receipt.promise);
  await render("private");
  await click("Personal notes");
  await type("Edited in the first workspace");
  await submit();
  expect(state.input?.readOnly).toBe(true);
  await submit();
  expect(state.save).toHaveBeenCalledTimes(1);
  state.workspace = "work-b";
  state.pad = { scope: "private", text: "", revision: "new-workspace" };
  await render("private");
  expect(host.find((el) => el.tagName === "TEXTAREA")).toHaveLength(0);
  const signal = state.save.mock.calls[0]?.[2] as AbortSignal | undefined;
  expect(signal?.aborted).toBe(true);
  await click("Personal notes");
  await act(async () => receipt.resolve({ scope: "private", text: "Old reply", revision: "saved-first" }));
  expect(state.input?.value).toBe("");
  expect(host.textContent).not.toContain("Notes saved");
  await type("Private edit in the second workspace");
  await render("shared");
  expect(host.find((el) => el.tagName === "TEXTAREA")).toHaveLength(0);
});

test("losing member access closes private notes and a viewer can only read shared notes", async () => {
  state.pad = { scope: "private", text: "Member notes", revision: "member" };
  await render("private");
  await click("Personal notes");
  expect(state.input?.value).toBe("Member notes");
  state.online = false;
  await render("private");
  expect(host.find((el) => el.tagName === "TEXTAREA")).toHaveLength(0);
  state.online = true;
  state.reader = { role: "viewer", device_id: "synthetic-member" };
  await render("private");
  expect(host.textContent).not.toContain("Personal notes");
  state.pad = { scope: "shared", text: "Shared with readers", revision: "viewer" };
  await render("shared");
  await click("Shared notes");
  expect(state.input?.value).toBe("Shared with readers");
  expect(state.input?.readOnly).toBe(true);
  expect(host.textContent).not.toContain("Save notes");
  expect(state.save).not.toHaveBeenCalled();
});

test("notes with credentials, control characters or too many UTF-16 units stay in the editor", async () => {
  state.pad = { scope: "private", text: "", revision: "first" };
  await render("private");
  await click("Personal notes");
  for (const invalid of [
    "password: sample-only",
    "Hidden\u202eDirection",
    "Hidden\u0000Control",
    "📒".repeat(2001),
  ]) {
    await type(invalid);
    await submit();
    expect(state.input?.value).toBe(invalid);
  }
  expect(state.save).not.toHaveBeenCalled();
});
