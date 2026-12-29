import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { RemoveAgent } from "@/features/agents/remove-agent";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, engine } = vi.hoisted(() => ({ call: vi.fn(), engine: { supported: true } }));
vi.mock("@/engine", async (original) => {
  const { useMutation } = await import("@tanstack/react-query");
  return {
    ...(await original<typeof import("@/engine")>()),
    useHas: () => engine.supported,
    useAction: (op: string, options?: { onSuccess?: () => void }) =>
      useMutation({ mutationFn: (input: unknown) => call(op, input), onSuccess: options?.onSuccess }),
  };
});
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div role="dialog">
      {children}
      {actions}
    </div>
  ),
}));

const agent = { id: "mira", name: "Mira" } as Agent;
const onRemoved = vi.fn();
const close = vi.fn();
const shown = [
  { label: "Goes", text: "Private notes" },
  { label: "Chat kept", text: "Shared notes" },
  {
    label: "Stays",
    text: "Its folder of files, linked folders, shared memories, tasks, receipts and activity records.",
  },
  { label: "Work stopped", text: "npm run dev" },
  {
    label: "Temporary folders",
    text: "Chausar removes private folders its commands used and retries if that fails. Saved command output and other temporary folders with files are kept.",
  },
  {
    label: "Temporary AI folders",
    text: "After deletion, Chausar will recheck 2 folders and remove only empty ones. Files and local copies stay. If cleanup fails, retry from Home.",
  },
];
let host: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
const initialLanguage = prefs.get().language;

beforeEach(() => {
  vi.clearAllMocks();
  engine.supported = true;
  client = new QueryClient();
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.unstubAllGlobals();
});

const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
const click = (name: string) => act(async () => void dispatch(host, button(name), "click", { button: 0 }));
const render = () =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <RemoveAgent agent={agent} returnTo={{ current: null }} close={close} onRemoved={onRemoved} />
      </QueryClientProvider>,
    ),
  );
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

it("requires a fresh owner review after a conflict, then sends the revision visibly reviewed", async () => {
  call
    .mockResolvedValueOnce({ revision: "before", shown })
    .mockRejectedValueOnce({ code: "conflict", message: "The agent removal review changed." })
    .mockResolvedValueOnce({ revision: "after", shown: [{ label: "Goes", text: "New private notes" }] })
    .mockResolvedValueOnce({ ok: true });
  await render();
  await settle();
  expect(host.textContent).toContain("Private notes");
  expect(host.textContent).toContain("Shared notes");
  expect(host.textContent).toContain("recheck 2 folders and remove only empty ones");
  await click("Delete");
  await settle();
  expect(call).toHaveBeenNthCalledWith(2, "agents.remove", { id: "mira", reviewed: "before" });
  expect(button("Delete")).toBeUndefined();
  await click("Review again");
  await settle();
  expect(host.textContent).toContain("New private notes");
  expect(host.textContent).not.toContain("recheck 2 folders");
  await click("Delete");
  await settle();
  expect(call).toHaveBeenNthCalledWith(4, "agents.remove", { id: "mira", reviewed: "after" });
  expect(onRemoved).toHaveBeenCalledOnce();
});

it("keeps the submitted review on an interrupted response and shows the review in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  call
    .mockResolvedValueOnce({ revision: "same", shown })
    .mockRejectedValueOnce({ code: "unavailable", message: "Synthetic interrupted response" })
    .mockResolvedValueOnce({ ok: true });
  await render();
  await settle();
  expect(host.textContent).toContain("चैट बनी रहेगी");
  expect(host.textContent).toContain("Shared notes");
  expect(host.textContent).toContain("साझा यादें");
  expect(host.textContent).toContain("यह काम रुक जाएगा");
  expect(host.textContent).toContain("npm run dev");
  expect(host.textContent).toContain("कमांड का सहेजा गया आउटपुट");
  expect(host.textContent).toContain("AI के अस्थायी फ़ोल्डर");
  expect(host.textContent).toContain("2 फ़ोल्डर फिर से जाँचेगा");
  expect(host.textContent).toContain("फ़ाइलें और स्थानीय कॉपियाँ बनी रहेंगी");
  expect(host.textContent).toContain("होम से फिर कोशिश करें");
  const actions = () => host.find((el) => el.tagName === "BUTTON");
  await act(async () => void dispatch(host, actions().at(-1)!, "click", { button: 0 }));
  await settle();
  expect(host.textContent).toContain("Synthetic interrupted response");
  engine.supported = false;
  await render();
  expect(onRemoved).not.toHaveBeenCalled();
  engine.supported = true;
  await render();
  expect(call).toHaveBeenCalledTimes(2);
  await act(async () => void dispatch(host, actions().at(-1)!, "click", { button: 0 }));
  await settle();
  expect(call).toHaveBeenNthCalledWith(2, "agents.remove", { id: "mira", reviewed: "same" });
  expect(call).toHaveBeenNthCalledWith(3, "agents.remove", { id: "mira", reviewed: "same" });
  expect(onRemoved).toHaveBeenCalledOnce();
});
