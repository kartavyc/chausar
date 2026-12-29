import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { AppInstalls, AppPackages } from "@/features/market/app-packages";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({ busy: false, action: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: (op: string) => ({
    data:
      op === "market.app_installs"
        ? [
            {
              installation: "mkp_1",
              title: "Paperwork",
              total: 2,
              saved: ["Notes"],
              revision: "r1",
              busy: state.busy,
            },
          ]
        : op === "market.sources"
          ? [
              {
                id: "src_a",
                kind: "address",
                title: "Cedar",
                problem: "That address did not answer.",
                read_at: 12345,
              },
            ]
          : {
              items: [
                {
                  id: "notes",
                  kind: "mcp",
                  version: "1.0.0",
                  title: "Paperwork",
                  source: { kind: "address", title: "Cedar", id: "src_a" },
                  publisher: { name: "Leaf" },
                  identity: { kind: "unsigned" },
                  companion_skills: ["meeting-notes"],
                },
              ],
            },
  }),
  useAction: () => ({ mutate: state.action }),
}));
vi.mock("@/features/market/updates", async (load) => ({
  ...(await load<typeof import("@/features/market/updates")>()),
  useRefreshCatalog: () => state.action,
}));
vi.mock("@/shell/role", () => ({ useCan: () => () => true }));
vi.mock("@/shell/router", async (load) => ({
  ...(await load<typeof import("@/shell/router")>()),
  Link: "a",
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Time: () => <time>12:00</time>,
  Button: "button",
}));
const initial = prefs.get();
afterEach(() => {
  prefs.set(initial);
  state.busy = false;
  vi.clearAllMocks();
});
it.each([
  ["en", "last saved list", "Undo installation"],
  ["hi", "सहेजी गई सूची", "इंस्टॉलेशन वापस लें"],
] as const)("shows cached matches and recovery without taking an action in %s", (language, saved, undo) => {
  prefs.set({ ...initial, language });
  const apps = renderToStaticMarkup(<AppPackages query="meeting" />);
  expect(apps).toContain(saved);
  expect(apps).toContain("Paperwork");
  expect(renderToStaticMarkup(<AppPackages query="other" />)).not.toContain("Paperwork");
  const interrupted = renderToStaticMarkup(<AppInstalls />);
  expect(interrupted).toContain(undo);
  expect(interrupted).toContain('aria-valuenow="50"');
  state.busy = true;
  expect(renderToStaticMarkup(<AppInstalls />)).not.toContain(undo);
  expect(state.action).not.toHaveBeenCalled();
});
