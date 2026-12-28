import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { CalendarFeed } from "@/features/routines/calendar-feed";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  host: true,
  online: true,
  supported: true,
  available: true,
  enabled: false,
  call: vi.fn(),
  mutate: vi.fn(),
  status: vi.fn(),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCurrentServer: () => ({ id: "local" }),
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useWorkspace: () => ({ id: "garden", name: "Garden" }),
  useHasAll: () => fixture.supported,
  useCall: () => fixture.call,
  useAction: () => ({ mutate: fixture.mutate }),
  useOp: (op: string) => {
    if (op === "people.me") return { data: { host_owner: fixture.host } };
    fixture.status(op);
    return { data: { available: fixture.available, enabled: fixture.enabled, revision: "fixture" } };
  },
}));

const original = prefs.get();
const render = () => renderToStaticMarkup(<CalendarFeed />);
afterEach(() => {
  prefs.set(original);
  Object.assign(fixture, { host: true, online: true, supported: true, available: true, enabled: false });
  vi.clearAllMocks();
});

it("keeps subscription controls off paired devices, offline screens and earlier engines", () => {
  for (const key of ["host", "online", "supported"] as const) {
    fixture[key] = false;
    expect(render()).toBe("");
    fixture[key] = true;
  }
  expect(fixture.status).not.toHaveBeenCalled();
});

it("only checks public status on open, with explicit creation, reveal and revocation", () => {
  const initial = render();
  expect(initial).toContain("Create private link");
  expect(initial).toContain("Garden");
  expect(initial).toContain("30 days");
  expect(initial).not.toContain("Show private link");
  fixture.enabled = true;
  const enabled = render();
  expect(enabled).toContain("Show private link");
  expect(enabled).toContain("Replace link");
  expect(enabled).toContain("Turn off subscription");
  expect(enabled).not.toContain("Create private link");
  fixture.available = false;
  const held = render();
  expect(held).not.toContain("Show private link");
  expect(held).toContain("Turn off subscription");
  expect(fixture.status.mock.calls.flat()).toEqual(Array(3).fill("routines.calendar_feed"));
  expect(fixture.call).not.toHaveBeenCalled();
  expect(fixture.mutate).not.toHaveBeenCalled();
});

it("explains the local subscription and revocation in Hindi", () => {
  prefs.set((previous) => ({ ...previous, language: "hi" }));
  expect(render()).toContain("निजी लिंक बनाएँ");
  fixture.enabled = true;
  expect(render()).toContain("सदस्यता बंद करें");
});
