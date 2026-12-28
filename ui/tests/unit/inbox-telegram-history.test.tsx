import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { asError, EngineError } from "@/engine/client";
import { TelegramGroupsEntry } from "@/features/inbox/telegram-groups";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const initial = {
  id: "approval",
  revision: "reviewed",
  state: "approved",
  group_name: "Workshop",
  group_id: "-50:3",
  connection_id: "shop",
  member_name: "Asha",
  member_id: "777",
  agent_id: "print",
  history: false,
};
const engine = {
  call: vi.fn(),
  refetch: vi.fn(),
  workspace: "one",
  member: initial,
  owner: true,
  supported: true,
};
vi.mock("@/shell/role", () => ({ useOwner: () => engine.owner }));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@/engine", () => ({
  asError,
  useWorkspace: () => ({ id: engine.workspace }),
  useCall: () => engine.call,
  useHasAll: (ops: string[]) => engine.supported || !ops.includes("inbox.telegram_group_history"),
  useOp: () => ({ data: [engine.member], refetch: engine.refetch }),
}));
vi.mock("@/kit", () => ({
  Button: ({ children, onClick }: ComponentProps<"button">) => <button onClick={onClick}>{children}</button>,
  Dialog: ({ about, children, actions }: { about: string; children: ReactNode; actions?: ReactNode }) => (
    <section>
      {about}
      {children}
      {actions}
    </section>
  ),
  Load: ({ query, children }: { query: { data: unknown }; children: (v: unknown) => ReactNode }) =>
    children(query.data),
  Tag: ({ children }: { children: ReactNode }) => <span>{children}</span>,
  Facts: ({ rows }: { rows: [string, string][] }) => <div>{rows.map(([, v]) => v).join(" ")}</div>,
  ErrorNote: ({ error }: { error: EngineError }) => <p>{error.message}</p>,
  Empty: () => null,
}));

const original = prefs.get();
let root: Root;
let page: Document;
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  Object.assign(engine, { workspace: "one", member: initial, owner: true, supported: true });
  engine.call.mockReset();
  engine.refetch.mockReset();
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.unstubAllGlobals();
});

const show = () => act(() => root.render(<TelegramGroupsEntry account={() => "Studio"} narrow={false} />));
async function click(label: string) {
  const target = page.body.find((e) => e.tagName === "BUTTON" && e.textContent === label).at(-1);
  if (!target) throw new Error(label);
  await act(() => void dispatch(page.body, target, "click"));
}

it("reviews one bot, topic and member and keeps the revision the owner saw", async () => {
  await show();
  await click("Telegram groups");
  expect(page.body.textContent).toContain("Current message only");
  await click("Include recent messages");
  expect(page.body.textContent).toContain("Asha · 777 Workshop · -50:3 Studio · shop print");
  expect(page.body.textContent).toContain("10 earlier texts");
  expect(engine.call).not.toHaveBeenCalled();
  engine.member = { ...initial, revision: "later", history: true };
  await show();
  engine.call.mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Changed" }));
  await click("Include recent messages");
  expect(engine.call).toHaveBeenCalledWith("inbox.telegram_group_history", {
    id: "approval",
    revision: "reviewed",
    enabled: true,
  });
  expect(engine.refetch).toHaveBeenCalledOnce();
  expect(page.body.textContent).toContain("This group request changed.");
  expect(page.body.textContent).toContain("Recent messages included");
});

it("hides unsupported and unapproved choices and drops the review on workspace change", async () => {
  engine.owner = false;
  await show();
  expect(page.body.textContent).toBe("");
  engine.owner = true;
  engine.supported = false;
  await show();
  await click("Telegram groups");
  expect(page.body.textContent).not.toContain("Include recent messages");
  engine.supported = true;
  engine.member = { ...initial, state: "pending" };
  await show();
  expect(page.body.textContent).not.toContain("Include recent messages");
  engine.member = initial;
  await show();
  await click("Include recent messages");
  engine.workspace = "two";
  await show();
  expect(page.body.textContent).not.toContain("10 earlier texts");
  expect(engine.call).not.toHaveBeenCalled();
});

it("turns history off separately from leaving in Hindi", async () => {
  prefs.set({ ...original, language: "hi" });
  engine.member = { ...initial, history: true };
  await show();
  await click("Telegram समूह");
  expect(page.body.textContent).toContain("हाल के संदेश शामिल हैं");
  const stop = "हाल के संदेश शामिल करना बंद करें";
  await click(stop);
  expect(page.body.textContent).toContain("सिर्फ़ मौजूदा संदेश");
  engine.call.mockImplementationOnce(async () => (engine.member = initial));
  await click(stop);
  expect(engine.call).toHaveBeenCalledWith("inbox.telegram_group_history", {
    id: "approval",
    revision: "reviewed",
    enabled: false,
  });
  expect(page.body.textContent).toContain("सिर्फ़ मौजूदा संदेश");
  expect(page.body.textContent).toContain("इस सदस्य के लिए समूह छोड़ें");
});
