import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { MemoryProvider } from "@/features/agents/memory-provider";
import { memoryProviderHi } from "@/features/agents/memory-provider-hi";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  save: vi.fn(),
  host: true,
  shared: false,
  revision: "off",
  stored: false,
  available: true,
  select: (_id: string) => {},
  inputs: new Map<number, (e: { target: { value: string } }) => void>(),
}));

vi.mock("@/engine", () => ({
  useHasAll: () => true,
  useWorkspace: () => ({ id: "ws" }),
  useStatus: () => ({ state: "online" }),
  useAction: () => ({ mutate: fixture.save }),
  useOp: (op: string) => ({
    data:
      op === "people.me"
        ? { host_owner: fixture.host }
        : {
            setting: {
              revision: fixture.revision,
              search: fixture.stored ? { source: "account", scope_id: "north", query: "Class times" } : null,
            },
            shared: fixture.shared,
            sources: fixture.available
              ? [
                  {
                    revision: "account",
                    title: "Studio",
                    address: "https://example.invalid/notes",
                    scope: "bank_id",
                    tool: "mcp.studio.recall",
                  },
                ]
              : [],
          },
  }),
}));

vi.mock("@/kit", () => ({
  Button: ({
    children,
    disabled,
    onClick,
  }: {
    children: ReactNode;
    disabled?: boolean;
    onClick: () => void;
  }) => (
    <button disabled={disabled} onClick={onClick}>
      {children}
    </button>
  ),
  Dialog: ({ children, actions, title }: { children: ReactNode; actions: ReactNode; title: string }) => (
    <section>
      {title}
      {children}
      {actions}
    </section>
  ),
  Field: ({ children, label }: { children: ReactNode; label: string }) => (
    <label>
      {label}
      {children}
    </label>
  ),
  Select: ({ onChange }: { onChange: typeof fixture.select }) => {
    fixture.select = onChange;
    return null;
  },
  Input: ({
    maxLength,
    onChange,
  }: {
    maxLength: number;
    onChange: (e: { target: { value: string } }) => void;
  }) => {
    fixture.inputs.set(maxLength, onChange);
    return null;
  },
  ErrorNote: () => null,
  toast: vi.fn(),
}));

let root: Root;
let host: Element;
const render = () =>
  act(async () =>
    root.render(<MemoryProvider agent={{ id: "agent", workspace_id: "ws", name: "Mira" } as Agent} />),
  );
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
async function click(label: string) {
  const el = button(label);
  if (!el) throw new Error(label);
  await act(async () => void dispatch(host, el, "click"));
}

beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.save.mockReset();
  fixture.inputs.clear();
  fixture.host = fixture.available = true;
  fixture.shared = fixture.stored = false;
  fixture.revision = "off";
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("reviews the exact scoped arguments and account before enabling a fixed search", async () => {
  await render();
  await click("Set up search");
  await act(async () => fixture.select("account"));
  await act(async () => {
    fixture.inputs.get(128)!({ target: { value: " north " } });
    fixture.inputs.get(500)!({ target: { value: " Class times " } });
  });
  await click("Review search");
  expect(host.textContent).toContain("https://example.invalid/notes");
  expect(host.textContent).toContain(JSON.stringify({ query: "Class times", bank_id: "north" }, null, 2));
  expect(fixture.save).not.toHaveBeenCalled();
  await click("Save automatic search");
  expect(fixture.save).toHaveBeenCalledExactlyOnceWith({
    agent_id: "agent",
    revision: "off",
    search: { source: "account", scope_id: "north", query: "Class times" },
  });
});

it("prevents a stale save and closes the review when host access ends", async () => {
  fixture.stored = true;
  await render();
  await click("Manage search");
  await click("Review search");
  fixture.revision = "other";
  await render();
  await click("Save automatic search");
  expect(fixture.save).not.toHaveBeenCalled();
  fixture.host = false;
  await render();
  expect(host.textContent).toBe("");
});

it("can turn off a revoked account in a shared workspace", async () => {
  fixture.stored = fixture.shared = true;
  fixture.available = false;
  fixture.revision = "r1";
  await render();
  await click("Manage search");
  expect(button("Review search")).toBeUndefined();
  await click("Turn off search");
  expect(fixture.save).toHaveBeenCalledExactlyOnceWith({ agent_id: "agent", revision: "r1", search: null });
  expect(memoryProviderHi["Outside memory for {name}"]).toContain("{name}");
});
