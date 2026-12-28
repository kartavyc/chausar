import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { Agent } from "@/engine";
import { CheckIns } from "@/features/agents/check-ins";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const state = vi.hoisted(() => ({ supported: true, save: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutate: state.save }),
  useOperations: () => ({ data: new Map(state.supported ? [["tasks.check_in_ready", {}]] : []) }),
  useOp: (name: string) =>
    ({
      "routines.list": { data: [] },
      "providers.choices": { data: { default: { provider_id: "fixture" } } },
      "routines.schedule_preview": { data: { next: [60_000] } },
    })[name] ?? {},
  useWorkspace: () => ({ id: "ws_fixture", timezone: "UTC" }),
}));
vi.mock("@/features/ai/use-providers", () => ({
  useProviders: () => ({
    query: { data: [] },
    list: [{ id: "fixture", default: true, answered_at: 1, connected: true, state: "ready" }],
  }),
}));
vi.mock("@/shell/asleep", () => ({ useAsleep: () => false }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Segmented: () => null,
  Switch: ({
    checked,
    onChange,
    label,
    hint,
  }: {
    checked: boolean;
    onChange: (value: boolean) => void;
    label: string;
    hint?: ReactNode;
  }) => (
    <>
      <button onClick={() => onChange(!checked)}>{label}</button>
      {hint}
    </>
  ),
}));

const before = prefs.get();
afterEach(() => {
  prefs.set(before);
  state.supported = true;
  state.save.mockReset();
  vi.unstubAllGlobals();
});

async function withCheckIns(
  run: (ui: { click: (label: string) => Promise<void>; text: () => string }) => Promise<void>,
) {
  const doc = new Document();
  const view = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  doc.defaultView = view;
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("getComputedStyle", () => ({ lineHeight: "16px" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  try {
    await act(() =>
      root.render(
        <TipProvider>
          <CheckIns a={{ id: "agt_fixture", name: "Mira", state: "active" } as Agent} />
        </TipProvider>,
      ),
    );
    await run({
      click: async (label) => {
        const button = host.find((node) => node.tagName === "BUTTON" && node.textContent === label)[0];
        expect(button, label).toBeDefined();
        await act(() => void dispatch(host, button!, "click", { button: 0 }));
      },
      text: () => host.textContent,
    });
  } finally {
    await act(() => root.unmount());
  }
}

it("keeps regular check-ins as the default and opts into the separate daily check", async () => {
  await withCheckIns(async (ui) => {
    await ui.click("Add check-in");
    expect(ui.text()).toContain("What should Mira check?");
    await ui.click("Schedule check-in");
    expect(state.save.mock.lastCall?.[0]).toMatchObject({ schedule: { cron: "0 9 * * 1-5" } });
    expect(state.save.mock.lastCall?.[0]).not.toHaveProperty("check");

    await ui.click("Review stale open tasks daily");
    expect(ui.text()).toContain("Private notes stay out.");
    await ui.click("Schedule check-in");
    expect(state.save.mock.lastCall?.[0]).toMatchObject({
      schedule: { cron: "0 9 * * *" },
      quiet: true,
      catch_up: "skip",
      check: { op: "tasks.check_in_ready", input: { agent_id: "agt_fixture" }, only_if: "not_empty" },
    });
  });
});

it("offers the review and its scope in Hindi", async () => {
  prefs.set({ ...before, language: "hi" });
  await withCheckIns(async (ui) => {
    await ui.click("जाँच जोड़ें");
    await ui.click("काफ़ी समय से खुले कामों की रोज़ समीक्षा करें");
    expect(ui.text()).toContain("निजी नोट शामिल नहीं होते।");
  });
});

it("keeps the regular form on an engine without task review", async () => {
  state.supported = false;
  await withCheckIns(async (ui) => {
    await ui.click("Add check-in");
    expect(ui.text()).toContain("What should Mira check?");
    expect(ui.text()).not.toContain("Review stale open tasks daily");
  });
});
