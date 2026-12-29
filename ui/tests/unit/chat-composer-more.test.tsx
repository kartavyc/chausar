import type { Agent } from "@/contracts";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ComposerMoreMenu, createComposerMore, MoreAction } from "@/features/chat/composer-more";
import { ChatModel } from "@/features/chat/chat-model";
import { Audience, SingleRecipient } from "@/features/chat/audience";
import { draftStore, park } from "@/features/chat/drafts";
import { DraftTools } from "@/features/chat/draft-tools";
import { prefs, TipProvider } from "@/kit";
import { Document, type Element } from "./fake-dom";

const workspace = { id: "w", name: "Press", state: "active" };
const local = {
  id: "local",
  name: "On device",
  kind: "local",
  default: true,
  connected: true,
  state: "ready",
  models: [],
};
const data: Record<string, unknown> = {};

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => workspace,
  useChosenWorkspace: () => [workspace, vi.fn()],
  useOp: (op: string) => ({ data: data[op] }),
  useAction: () => ({}),
  useOperations: () => ({ data: new Map() }),
  useHas: () => true,
  usePatch: () => vi.fn(),
}));
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useMay: () => true,
  useOwner: () => true,
}));
vi.mock("@/features/agents/use-agents", async (original) => ({
  ...(await original<typeof import("@/features/agents/use-agents")>()),
  usePeople: () => ({ me: { role: "owner" } }),
}));

let root: ReturnType<typeof createRoot>;
let host: Element;
const before = prefs.get();

beforeEach(() => {
  const doc = new Document();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {}, clearTimeout, setTimeout };
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

it("keeps actions local to one composer and drops stale or revoked menu selections", async () => {
  const first = createComposerMore();
  const second = createComposerMore();
  const choose = vi.fn();
  const render = (text: string, disabled = false) =>
    act(() =>
      root.render(
        <>
          <textarea />
          <MoreAction
            more={first}
            slot="computer"
            label="Use computer"
            disabled={disabled}
            onSelect={() => choose(text)}
          >
            <button>Use computer</button>
          </MoreAction>
          <MoreAction more={second} slot="computer" label="Use computer" onSelect={() => choose("second")} />
        </>,
      ),
    );
  await render("first");
  const field = host.firstChild as Element;
  field.focus();
  expect(host.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  const action = first.items.get().computer!;
  await render("edited");
  expect(host.ownerDocument.activeElement).toBe(field);
  expect(first.items.get().computer).toBe(action);
  action.onSelect!();
  expect(choose).toHaveBeenCalledWith("edited");
  await render("busy", true);
  expect(first.items.get().computer?.disabled).toBe(true);
  first.items.get().computer!.onSelect!();
  action.onSelect!();
  expect(choose).toHaveBeenCalledTimes(1);
  second.items.get().computer!.onSelect!();
  expect(choose).toHaveBeenLastCalledWith("second");
  const old = second.items.get().computer!;
  await act(() => root.render(null));
  old.onSelect!();
  expect(choose).toHaveBeenCalledTimes(2);
  expect(second.items.get().computer).toBeUndefined();
});

it("keeps unsaved and uncertain delivery warnings visible outside More in both languages", async () => {
  const more = createComposerMore();
  const source = draftStore(null);
  const save = () => park(source);
  const render = (busy = false) =>
    act(() =>
      root.render(<DraftTools more={more} inline busy={busy} source={source} save={save} focus={() => {}} />),
    );
  source.set((d) => ({ ...d, text: "Private draft" }));
  await render();
  expect(more.items.get().save?.shortcut).toBe("mod+s");
  await act(() => more.items.get().save!.onSelect!());
  expect(source.get().saved[0]?.text).toBe("Private draft");
  expect(more.items.get().drafts?.label).toBe("Saved drafts (1)");
  expect(host.textContent).toBe("");
  await render(true);
  expect(more.items.get().drafts).toBeUndefined();
  expect(more.items.get().save).toBeUndefined();
  prefs.set({ ...before, language: "hi" });
  await render();
  expect(more.items.get().drafts?.label).toBe("सहेजे ड्राफ़्ट (1)");
  await act(() =>
    source.set((d) => ({
      ...d,
      unsaved: true,
      saved: d.saved.map((entry) => ({ ...entry, uncertain: true })),
    })),
  );
  expect(more.items.get().save).toBeUndefined();
  expect(more.items.get().drafts).toBeUndefined();
  expect(host.textContent).toContain("सहेजे ड्राफ़्ट (1)");
  expect(host.textContent).not.toContain("Private draft");
  expect(host.find((el) => el.getAttribute("role") === "alert")).toHaveLength(1);
  expect(host.find((el) => el.getAttribute("role") === "status")).toHaveLength(1);
  prefs.set({ ...before, language: "en" });
  await render();
  expect(host.textContent).toContain("Delivery was not confirmed.");
  expect(host.textContent).toContain("Copy your text before leaving.");
});

it("leaves shared, invited and unknown audiences in view and keeps the workspace switch available", async () => {
  const more = createComposerMore();
  const alone = { workspace_id: "w", pending_invite: false, other_devices: 0 };
  data["workspaces.list"] = [workspace];
  const render = () =>
    act(() =>
      root.render(
        <SingleRecipient value={true}>
          <Audience more={more} />
        </SingleRecipient>,
      ),
    );
  data["people.audiences"] = [alone];
  await render();
  expect(host.textContent).toBe("");
  expect(more.items.get().audience?.hint).toContain("Press");
  for (const [audience, label] of [
    [[{ ...alone, pending_invite: true }], "Open invitation"],
    [[{ ...alone, other_devices: 1 }], "Shared workspace"],
    [[], "Access not confirmed"],
  ] as const) {
    data["people.audiences"] = audience;
    await render();
    expect(host.textContent).toContain(label);
    expect(more.items.get().audience).toBeUndefined();
  }
  data["workspaces.list"] = [workspace, { ...workspace, id: "second" }];
  data["people.audiences"] = [alone, { ...alone, workspace_id: "second" }];
  await render();
  expect(host.textContent).toContain("Press");
  expect(more.items.get().audience).toBeUndefined();
});

it("keeps paid defaults, explicit choices and unavailable models visible", async () => {
  const more = createComposerMore();
  const render = (model?: string) =>
    act(() =>
      root.render(
        <ChatModel
          more={more}
          team={[{ id: "one", name: "Studio" } as Agent]}
          choice={model ? { provider_id: "local", model } : null}
        />,
      ),
    );
  data["providers.list"] = [local];
  await render();
  expect(host.textContent).toBe("");
  expect(more.items.get().model?.label).toBe("AI for this chat");
  await render("Pro");
  expect(host.textContent).toContain("Pro");
  data["providers.list"] = [{ ...local, name: "Studio account", kind: "api" }];
  await render();
  expect(host.textContent).toContain("Studio account");
  data["providers.list"] = [{ ...local, state: "unhealthy" }];
  await render();
  expect(host.textContent).toContain("Unavailable");
});

it("keeps the keyboard trigger mounted as actions change and removes it when none are offered", async () => {
  const more = createComposerMore();
  const render = (label?: string) =>
    act(() =>
      root.render(
        <TipProvider>
          <ComposerMoreMenu more={more} tools={[]} />
          {label && <MoreAction more={more} slot="drafts" label={label} onSelect={() => {}} />}
        </TipProvider>,
      ),
    );
  await render();
  expect(more.trigger.current).toBeNull();
  await render("Saved drafts (1)");
  const trigger = more.trigger.current!;
  expect(trigger.getAttribute("aria-label")).toBe("More actions");
  expect(trigger.getAttribute("aria-haspopup")).toBe("menu");
  trigger.focus();
  await render("Saved drafts (2)");
  expect(more.trigger.current).toBe(trigger);
  expect(host.ownerDocument.activeElement).toBe(trigger);
  await render();
  expect(more.trigger.current).toBeNull();
});
