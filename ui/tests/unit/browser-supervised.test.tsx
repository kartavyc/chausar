import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { SupervisedProfiles } from "@/features/browser/supervised";
import { dispatch, Document, type Element } from "./fake-dom";

const mocks = vi.hoisted(() => ({
  host: true,
  call: vi.fn(),
  mutate: vi.fn(),
  navigate: vi.fn(),
}));

vi.mock("@/engine", () => ({
  asError: (error: Error) => error,
  useCall: () => mocks.call,
  useCurrentServer: () => ({ id: "local" }),
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useWorkspace: () => ({ id: "workspace", name: "Test workspace" }),
  useAction: (op: string, hooks?: { onSuccess?: () => void }) => ({
    mutate: (input: unknown) => {
      mocks.mutate(op, input);
      hooks?.onSuccess?.();
    },
  }),
  useOp: (op: string) => ({
    data: {
      "people.me": { host_owner: mocks.host },
      "browser.supervised_profiles": [{ id: "profile", name: "Test profile", open: true }],
      "browser.supervised_assignments": [
        { id: "assignment", origin: "https://catalogue.test:8443", agent_id: "reader" },
      ],
      "conversations.list": [
        {
          id: "direct-chat",
          title: "Catalogue notes",
          agent_ids: ["reader"],
          kind: "direct",
          state: "open",
          active: [],
          queued: 0,
        },
        {
          id: "group-chat",
          title: "Other chat",
          agent_ids: ["reader"],
          kind: "group",
          state: "open",
          active: [],
          queued: 0,
        },
      ],
    }[op],
  }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({
    query: {},
    team: [{ id: "reader", name: "Reader" }],
    byId: new Map([["reader", { name: "Reader" }]]),
  }),
}));
vi.mock("@/shell/router", () => ({ go: mocks.navigate }));
vi.mock("@/i18n", () => ({
  t: (text: string, values?: Record<string, string>) =>
    text.replace(/\{(\w+)\}/g, (_, key: string) => values?.[key] ?? key),
}));
vi.mock("@/i18n/said", () => ({ said: (value: string) => value }));
vi.mock("@/kit", () => ({
  Button: ({ children, busy: _busy, ...props }: ComponentProps<"button"> & { busy?: boolean }) => (
    <button {...props}>{children}</button>
  ),
  Dialog: ({ title, actions, children }: { title: string; actions: ReactNode; children: ReactNode }) => (
    <div role="dialog">
      <h2>{title}</h2>
      {children}
      {actions}
    </div>
  ),
  Field: ({ label, children }: { label: string; children: ReactNode }) => (
    <label>
      {label}
      {children}
    </label>
  ),
  Input: (props: ComponentProps<"input">) => <input {...props} />,
  Load: ({ query, children }: { query: { data: unknown }; children: (data: unknown) => ReactNode }) =>
    children(query.data),
  Section: ({ title, children }: { title: string; children: ReactNode }) => (
    <section>
      <h2>{title}</h2>
      {children}
    </section>
  ),
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) =>
    options.map(({ value, label }) => (
      <button type="button" key={value} onClick={() => onChange(value)}>
        {label}
      </button>
    )),
  confirm: vi.fn(),
  toast: vi.fn(),
}));

let root: ReturnType<typeof createRoot> | undefined;

async function mount() {
  const document = new Document();
  const view = Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} });
  document.defaultView = view;
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", view);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  await act(() => root!.render(<SupervisedProfiles />));
  const click = (label: string) =>
    act(async () => {
      dispatch(host, host.find((n) => n.tagName === "BUTTON" && n.textContent === label)[0]!, "click", {
        button: 0,
      });
    });
  return { host, click };
}

function props<T>(node: Element): T {
  return Object.entries(node).find(([key]) => key.startsWith("__reactProps"))?.[1] as T;
}

afterEach(async () => {
  if (root) await act(() => root?.unmount());
  root = undefined;
  mocks.host = true;
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it("requires a chosen passage and sends only the review stamp to the selected direct chat", async () => {
  mocks.call.mockResolvedValue({
    review: "review-id",
    origin: "https://catalogue.test:8443",
    profile_name: "Test profile",
    recipient: {
      agent_id: "reader",
      agent_name: "Reader",
      conversation_id: "direct-chat",
      conversation_title: "Catalogue notes",
    },
    excerpts: [
      { stamp: "first", text: "Blue mug" },
      { stamp: "second", text: "Green bowl" },
    ],
  });
  const { host, click } = await mount();
  await click("Test profile");
  await click("https://catalogue.test:8443 · Reader");
  expect(host.textContent).not.toContain("Other chat");
  await click("Catalogue notes");
  await click("Review visible text");
  expect(mocks.call).toHaveBeenCalledWith(
    "browser.supervised_review",
    {
      profile: "profile",
      assignment: "assignment",
      conversation: "direct-chat",
    },
    expect.any(AbortSignal),
  );
  expect(host.textContent).toContain("Green bowl");
  expect(mocks.mutate).not.toHaveBeenCalled();

  const radio = host.find(
    (n) => n.tagName === "INPUT" && props<ComponentProps<"input">>(n).type === "radio",
  )[1]!;
  await act(() => props<ComponentProps<"input">>(radio).onChange!({} as never));
  const question = host
    .find((n) => n.tagName === "LABEL" && n.textContent === "Question for the agent")[0]!
    .find((n) => n.tagName === "INPUT")[0]!;
  await act(() =>
    props<ComponentProps<"input">>(question).onChange!({ target: { value: "Is it green?" } } as never),
  );
  const form = host.find((n) => n.getAttribute("id") === "supervised-excerpt")[0]!;
  await act(() => props<ComponentProps<"form">>(form).onSubmit!({ preventDefault() {} } as never));
  expect(mocks.mutate).toHaveBeenCalledExactlyOnceWith("browser.supervised_share", {
    review: "review-id",
    stamp: "second",
    question: "Is it green?",
  });
  expect(host.textContent).not.toContain("Green bowl");
  expect(host.textContent).toContain("Reply requested");
});

it("does not show supervision controls on a paired owner device", async () => {
  mocks.host = false;
  const { host } = await mount();
  expect(host.textContent).toBe("");
  expect(mocks.call).not.toHaveBeenCalled();
});
