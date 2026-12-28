import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { Inventory } from "@/contracts";
import { SupervisedProfiles } from "@/features/browser/supervised";
import { dispatch, Document, type Element } from "./fake-dom";

const mocks = vi.hoisted(() => ({
  host: true,
  desktop: false,
  profileOpen: true,
  call: vi.fn(),
  mutate: vi.fn(),
  navigate: vi.fn(),
}));

const profile = { id: "profile", name: "Test profile" };
const grant = { id: "assignment", origin: "https://catalogue.test:8443", agent_id: "reader" };
const machine = {
  id: "rcm_test",
  workspace_id: "workspace",
  scope: "private",
  agent_id: "reader",
  state: "stopped",
  created_at: 1,
  updated_at: 2,
  metering: "unknown",
  recovery_pending: false,
} as const;
const inventory: Inventory = {
  configured: true,
  machines: [machine],
  assignments: [{ machine_id: machine.id, agent_id: "reader" }],
};

vi.mock("@/engine", () => ({
  asError: (error: Error) => error,
  useCall: () => mocks.call,
  useCurrentServer: () => ({ id: "local", url: "http://127.0.0.1:1234" }),
  useHas: () => true,
  useHasAll: () => true,
  useStatus: () => ({ state: "online" }),
  useWorkspace: () => ({ id: "workspace", name: "Test workspace" }),
  useAction: (op: string, hooks?: { onSuccess?: () => void }) => ({
    mutate: (input: unknown) => {
      mocks.mutate(op, input);
      hooks?.onSuccess?.();
    },
  }),
  useOp: (op: string) => ({
    refetch: vi.fn(),
    data: {
      "people.me": { host_owner: mocks.host },
      "browser.supervised_profiles": [{ ...profile, open: mocks.profileOpen }],
      "browser.supervised_assignments": [grant],
      "computer.machine_list": inventory,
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
  ErrorNote: ({ error }: { error: Error }) => <p role="alert">{error.message}</p>,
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
  if (mocks.desktop)
    Object.assign(view, { __CHAUSAR__: { platform: "desktop", url: "http://127.0.0.1:1234" } });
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
  mocks.desktop = false;
  mocks.profileOpen = true;
  vi.clearAllMocks();
  mocks.call.mockReset();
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
  mocks.desktop = true;
  const { host } = await mount();
  expect(host.textContent).toBe("");
  expect(mocks.call).not.toHaveBeenCalled();
});

const recoveryLabel = "Recover browser access after replacing a host";

async function reviewRecovery() {
  mocks.desktop = true;
  mocks.profileOpen = false;
  const view = await mount();
  await view.click(profile.name);
  await view.click(`${grant.origin} · Reader`);
  await view.click(recoveryLabel);
  await view.click("Private computer for Reader");
  expect(mocks.call).not.toHaveBeenCalled();
  return view;
}

function recoveryReplies(current: Inventory, open: boolean, assignments = [grant]) {
  mocks.call.mockImplementation(async (op: string) => {
    switch (op) {
      case "computer.machine_list":
        return current;
      case "browser.supervised_profiles":
        return [{ ...profile, open }];
      case "browser.supervised_assignments":
        return assignments;
      case "browser.supervised_open":
        return {};
      default:
        throw new Error("Unexpected operation");
    }
  });
}

it("opens the existing workspace site only on explicit owner action and leaves sign-in to the owner", async () => {
  recoveryReplies(inventory, false);
  const { host, click } = await reviewRecovery();
  expect(host.textContent).toContain("If the site asks, sign in yourself.");
  await click("Open site to sign in");
  expect(mocks.call.mock.calls.map(([op]) => op)).toEqual([
    "computer.machine_list",
    "browser.supervised_profiles",
    "browser.supervised_assignments",
    "browser.supervised_open",
  ]);
  expect(mocks.call).toHaveBeenLastCalledWith(
    "browser.supervised_open",
    { profile: profile.id, assignment: grant.id },
    expect.any(AbortSignal),
  );
  expect(mocks.mutate).not.toHaveBeenCalled();
  expect(host.textContent).toContain("sign in there if needed");
});

it("preserves an open window that appeared after the owner chose a computer", async () => {
  recoveryReplies(inventory, true);
  const { host, click } = await reviewRecovery();
  await click("Open site to sign in");
  expect(mocks.call).toHaveBeenCalledTimes(3);
  expect(mocks.mutate).not.toHaveBeenCalled();
  expect(host.textContent).toContain("This profile already has a window open.");
});

const staleCases: [string, Inventory, (typeof grant)[]][] = [
  ["replaced computer record", { ...inventory, machines: [{ ...machine, updated_at: 3 }] }, [grant]],
  ["ongoing machine recovery", { ...inventory, machines: [{ ...machine, recovery_pending: true }] }, [grant]],
  ["missing computer assignment", { ...inventory, assignments: [] }, [grant]],
  [
    "computer from another workspace",
    { ...inventory, machines: [{ ...machine, workspace_id: "elsewhere" }] },
    [grant],
  ],
  ["revoked site assignment", inventory, []],
];

it.each(staleCases)("rejects a stale review after a %s", async (_, current, assignments) => {
  recoveryReplies(current, false, assignments);
  const { host, click } = await reviewRecovery();
  await click("Open site to sign in");
  expect(mocks.call).toHaveBeenCalledTimes(3);
  expect(mocks.mutate).not.toHaveBeenCalled();
  expect(host.textContent).toContain("The computer, profile or site assignment changed.");
});

it("keeps recovery out of the web client even for a host owner", async () => {
  const { host, click } = await mount();
  await click(profile.name);
  await click(`${grant.origin} · Reader`);
  expect(host.textContent).not.toContain(recoveryLabel);
});

it("discards an in-flight check when the desktop loses host-owner access", async () => {
  const { click } = await reviewRecovery();
  let finish!: (value: Inventory) => void;
  const checking = new Promise<Inventory>((resolve) => {
    finish = resolve;
  });
  recoveryReplies(inventory, false);
  mocks.call.mockImplementationOnce(() => checking);
  await click("Open site to sign in");
  const signal = mocks.call.mock.calls[0]?.[2] as AbortSignal;
  mocks.host = false;
  await act(() => root!.render(<SupervisedProfiles />));
  expect(signal.aborted).toBe(true);
  await act(() => finish(inventory));
  expect(mocks.call).toHaveBeenCalledTimes(3);
  expect(mocks.mutate).not.toHaveBeenCalled();
});
