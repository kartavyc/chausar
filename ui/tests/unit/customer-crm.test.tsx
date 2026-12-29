import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { CustomerBalance, balances } from "@/features/customers/balances";
import { LastFollowUp } from "@/features/customers/last-follow-up";
import RecordsScreen from "@/features/records/screen";
import { placeOf } from "@/features/records/kinds";
import CustomersScreen from "@/features/customers/screen";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  owner: true,
  hasTags: true,
  fail: false,
  count: 0,
  invoices: [
    {
      invoice: "bill-a",
      customer: "a",
      number: "M-01",
      currency: "INR",
      minor: 450000,
      days_late: 1,
      due_date: "2026-12-28",
    },
    { invoice: "bill-b", customer: "b", number: "M-02", currency: "INR", minor: 350000, days_late: 0 },
    { invoice: "no-buyer", customer: null, number: "Other", currency: "INR", minor: 200000, days_late: 0 },
  ],
  filters: new URLSearchParams(),
  read: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useAction: () => ({ isPending: false }),
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useOp: (name: string, input: unknown, options: unknown) => {
    fixture.read(name, input, options);
    if (name === "people.me")
      return {
        data: fixture.owner ? { role: "owner" } : { role: "viewer", may: ["objects.query", "objects.get"] },
      };
    if (name === "objects.types")
      return {
        data: ["customer", "lead", "sponsor"].map((name) => ({
          name,
          title: name,
          plural: name + "s",
          fields: [],
          title_field: "name",
        })),
      };
    if (name === "money.receivables")
      return {
        data: { invoices: fixture.invoices },
        error: fixture.fail ? { message: "Balance read failed" } : null,
      };
    if (name === "outreach.about")
      return {
        data: {
          last_sent_on: "2026-12-28",
          sequences: [
            { id: "later", purpose: "follow_up", state: "attention", last_sent_at: Date.UTC(2026, 11, 28) },
            { id: "earlier", purpose: "follow_up", state: "finished", last_sent_at: Date.UTC(2026, 11, 27) },
          ],
        },
        error: fixture.fail ? { message: "Follow-up unavailable" } : null,
      };
    if (name === "objects.type_get") {
      const fields =
        (input as { name: string }).name === "lead"
          ? [{ key: "source", kind: "select", options: ["referral", "website"] }]
          : [{ key: "tags", kind: "multi_select", removed: !fixture.hasTags }];
      return { data: { fields } };
    }
    if (name === "objects.query" && fixture.count)
      return {
        data: {
          rows: [
            {
              id: "a",
              type: "customer",
              title: "Meera",
              state: "active",
              fields: { phone: "+919800000001", city: "Pune" },
            },
          ],
          total: fixture.count,
        },
      };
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

vi.mock("@/features/records/agent-tables", () => ({ AgentTables: () => null }));
vi.mock("@/features/dashboards/add-records", () => ({ AddRecords: () => null }));

const view = () => renderToStaticMarkup(<CustomersScreen />);

beforeEach(() => {
  fixture.filters = new URLSearchParams();
  fixture.owner = true;
  fixture.fail = false;
  fixture.count = 0;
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
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.type_get",
    { name: "lead" },
    { enabled: false, topics: ["object_types", "devices"] },
  );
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

it("offers a single create action and a table picker instead of a second default customer list", () => {
  expect(view().match(/Add a customer/g)).toHaveLength(1);
  expect(view()).toContain('href="/records"');
  expect(view()).toContain('href="/records/files"');
  fixture.read.mockClear();
  const tables = renderToStaticMarkup(
    <TipProvider>
      <RecordsScreen />
    </TipProvider>,
  );
  expect(tables).toContain("Customer fields and views");
  expect(tables).toContain("/records?type=sponsor");
  expect(tables).not.toContain("Add a customer");
  expect(fixture.read.mock.calls.some(([op]) => op === "objects.query")).toBe(false);
  fixture.filters.set("type", "removed_table");
  expect(
    renderToStaticMarkup(
      <TipProvider>
        <RecordsScreen />
      </TipProvider>,
    ),
  ).toContain("This table is unavailable.");
  expect(fixture.read.mock.calls.some(([op]) => op === "objects.query")).toBe(false);
});

it("keeps old implicit customer filters, sorting and specialist entry panels intact", () => {
  const where = [{ field: "city", op: "eq", value: "Pune" }];
  fixture.filters = new URLSearchParams({
    q: "Meera",
    f: JSON.stringify(where),
    sort: "city:desc",
    panel: "entry:a",
  });
  expect(
    renderToStaticMarkup(
      <TipProvider>
        <RecordsScreen />
      </TipProvider>,
    ),
  ).toContain("/customers?add=customer");
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({
      type: "customer",
      search: "Meera",
      where,
      sort: [{ field: "city", dir: "desc" }],
    }),
    expect.anything(),
  );
  expect(placeOf({ type: "customer", id: "a" })).toBe("customer");
  for (const type of ["person", "organisation", "lead", "sponsor"])
    expect(placeOf({ type, id: "a" })).toBe("entry");
});

it("keeps large directories paged, shows a singular count and never reads a brief for every row", () => {
  fixture.count = 1;
  const html = view();
  expect(html).toContain("1 customer");
  expect(html).not.toContain("1 customers");
  expect(html).toContain("+91 98000 00001");
  expect(html).toContain("₹4,500");
  expect(html).not.toContain("₹3,500");
  expect(html).toContain("1 day overdue");
  fixture.count = 1201;
  expect(view()).toContain("1–50 of 1201");
  expect(fixture.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({ limit: 50, offset: 0 }),
    expect.anything(),
  );
  expect(fixture.read.mock.calls.some(([op]) => op === "briefings.customer" || op === "outreach.about")).toBe(
    false,
  );
});

it("uses only current open invoice balances by buyer and currency and links follow-up attempts without assuming delivery", () => {
  const byId = balances([
    ...fixture.invoices,
    { invoice: "a2", customer: "a", currency: "INR", minor: 15, days_late: 0 },
    { invoice: "a3", customer: "a", currency: "USD", minor: 1, days_late: 0 },
  ]);
  expect(byId.size).toBe(2);
  expect([...byId.get("a")!.amounts]).toEqual([
    ["INR", 450015],
    ["USD", 1],
  ]);
  const html = renderToStaticMarkup(
    <>
      <CustomerBalance id="a" />
      <LastFollowUp id="a" />
    </>,
  );
  expect(html).toContain("1 open invoice");
  expect(byId.get("a")?.invoices.map((i) => i.invoice)).toEqual(["bill-a", "a2", "a3"]);
  expect(html).toContain("₹4,500");
  expect(html).toContain("Last follow-up attempt");
  expect(html).toContain("28 Dec 2026");
  expect(html).not.toMatch(/M-02|Other|paid|delivered|sent/i);
  expect(fixture.read).toHaveBeenCalledWith(
    "outreach.about",
    { type: "customer", id: "a", purpose: "follow_up" },
    expect.objectContaining({ enabled: true }),
  );
  expect(renderToStaticMarkup(<CustomerBalance id="c" />)).toContain("No open invoice balance");
  prefs.set((p) => ({ ...p, language: "hi" }));
  const hindi = renderToStaticMarkup(
    <>
      <CustomerBalance id="a" />
      <LastFollowUp id="a" />
    </>,
  );
  expect(hindi).toContain("1 बकाया बिल");
  expect(hindi).toContain("दोबारा संपर्क की आख़िरी कोशिश");
});

it("drops cached amounts and contact attempts on a failed refresh or lost access", () => {
  const panel = () =>
    renderToStaticMarkup(
      <>
        <CustomerBalance id="a" />
        <LastFollowUp id="a" />
      </>,
    );
  fixture.fail = true;
  const failed = panel();
  expect(failed).toContain("Balance read failed");
  expect(failed).toContain("Follow-up unavailable");
  expect(failed).not.toMatch(/4,500|M-01|28 Dec|No open invoice balance/);
  fixture.fail = false;
  fixture.owner = false;
  fixture.count = 1;
  expect(panel()).toBe("");
  expect(view()).not.toMatch(/4,500|Still owed|More tables|Client files|Export|Add a customer/);
  expect(
    renderToStaticMarkup(
      <TipProvider>
        <RecordsScreen />
      </TipProvider>,
    ),
  ).not.toContain("sponsor");
  for (const name of ["money.receivables", "outreach.about"])
    expect(fixture.read).toHaveBeenCalledWith(
      name,
      expect.anything(),
      expect.objectContaining({ enabled: false }),
    );
});
