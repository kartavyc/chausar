import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import CustomersScreen from "@/features/customers/screen";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  owner: true,
  hasTags: true,
  filters: new URLSearchParams(),
  read: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useAction: () => ({ isPending: false }),
  useStatus: () => ({ state: "online" }),
  useOp: (name: string, input: unknown, options: unknown) => {
    fixture.read(name, input, options);
    if (name === "people.me")
      return {
        data: fixture.owner ? { role: "owner" } : { role: "viewer", may: ["objects.query", "objects.get"] },
      };
    if (name === "objects.type_get") {
      const fields =
        (input as { name: string }).name === "lead"
          ? [{ key: "source", kind: "select", options: ["referral", "website"] }]
          : [{ key: "tags", kind: "multi_select", removed: !fixture.hasTags }];
      return { data: { fields } };
    }
    return { data: { rows: [], total: 0 } };
  },
}));

vi.mock("@/shell/router", () => ({
  go: vi.fn(),
  Link: ({ children, to }: { children: string; to: string }) => <a href={to}>{children}</a>,
  useQueryValue: (key: string) => [fixture.filters.get(key), vi.fn()],
}));
vi.mock("@/shell/page-bar", () => ({ PageBar: ({ actions }: { actions: React.ReactNode }) => actions }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/customers/brief", () => ({ FollowUps: () => null }));

const view = () => renderToStaticMarkup(<CustomersScreen />);

beforeEach(() => {
  fixture.owner = true;
  fixture.hasTags = true;
  fixture.read.mockClear();
});
afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it("queries leads by their source and presents the CRM controls in Hindi", () => {
  fixture.filters = new URLSearchParams({ state: "lead", source: "referral", tag: "unused" });
  prefs.set((p) => ({ ...p, language: "hi" }));
  const html = view();
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({
      type: "lead",
      where: [{ field: "source", op: "eq", value: "referral" }],
    }),
    expect.objectContaining({ enabled: true }),
  );
  expect(html).toContain("संभावित ग्राहक जोड़ें");
  expect(html).toContain("स्रोत से छाँटें");
  expect(html).toContain("कोई संभावित ग्राहक मेल नहीं खाता");
});

it("queries former customers and whole tags together", () => {
  fixture.filters = new URLSearchParams({ state: "churned", source: "website", tag: "  Repeat  " });
  expect(view()).toContain("Former customers");
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({
      type: "customer",
      where: [
        { field: "state", op: "eq", value: "churned" },
        { field: "tags", op: "contains", value: "Repeat" },
      ],
    }),
    expect.objectContaining({ enabled: true }),
  );
});

it("ignores owner-only filters after a role change", () => {
  fixture.owner = false;
  fixture.filters = new URLSearchParams({ state: "lead", source: "referral", tag: "private" });
  const html = view();
  expect(fixture.read).toHaveBeenCalledWith("objects.type_get", { name: "lead" }, { enabled: false });
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({
      type: "customer",
      where: [],
    }),
    expect.objectContaining({ enabled: true }),
  );
  expect(html).not.toMatch(/Add a lead|Lead records|Filter by tag|Filter by source|Add a customer/);
});

it("keeps old tag URLs usable if the workspace removed tags from customers", () => {
  fixture.hasTags = false;
  fixture.filters = new URLSearchParams({ tag: "retail" });
  expect(view()).not.toContain("Filter by tag");
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({ type: "customer", where: [] }),
    expect.objectContaining({ enabled: true }),
  );
});
