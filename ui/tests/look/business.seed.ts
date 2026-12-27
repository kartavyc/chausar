/** Invented customers, invoices in every state, and dashboards, made only by the engine's own operations. */
type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;
type Obj = { id: string };

const PEOPLE: [string, string, string, string, string][] = [
  ["Asha Traders", "Pune", "Maharashtra", "asha@example.in", "+91 98000 00001"],
  ["Meera Joshi", "Nashik", "Maharashtra", "meera.joshi@example.in", "+91 98000 00002"],
  [
    "Kiran Fabrics and Garments Private Limited",
    "Surat",
    "Gujarat",
    "accounts.department@kiranfabrics-and-garments.example.in",
    "+91 98000 00003",
  ],
  ["Dev Anand Patel", "Ahmedabad", "Gujarat", "dev@example.in", "+91 98000 00004"],
  ["Lakshmi Stores", "Chennai", "Tamil Nadu", "lakshmi@example.in", "+91 98000 00005"],
  ["Farhan Sheikh", "Hyderabad", "Telangana", "farhan@example.in", "+91 98000 00006"],
  ["Gita Nair", "Kochi", "Kerala", "gita@example.in", "+91 98000 00007"],
  ["Hari Om Medical", "Jaipur", "Rajasthan", "hariom@example.in", "+91 98000 00008"],
  ["Isha Verma", "Lucknow", "Uttar Pradesh", "isha@example.in", "+91 98000 00009"],
  ["Jaswant Singh", "Amritsar", "Punjab", "jaswant@example.in", "+91 98000 00010"],
];

export type Seen = {
  customers: string[];
  invoices: { draft: string; issued: string; paid: string; credited: string; part: string };
  dashboard: string;
  customerDash: string;
};

export async function seedBusiness(call: Call, ws: string): Promise<Seen> {
  const c = (op: string, input: unknown = {}) => call(op, input, ws);
  const customers: string[] = [];
  const cu = (i: number) => customers[i] as string;
  for (const [i, [name, city, region, email, phone]] of PEOPLE.entries()) {
    const o = (await c("objects.create", {
      type: "customer",
      fields: {
        name,
        city,
        region,
        email,
        phone,
        since: `2025-0${(i % 9) + 1}-1${i % 9}`,
        ...(i % 3 === 0 ? { tax_id: "27AAAAA0000A1Z5" } : {}),
        ...(i === 0
          ? { notes: "Pays by UPI on the first week of the month. Prefers messages in the morning." }
          : {}),
      },
    })) as Obj;
    customers.push(o.id);
  }
  await c("objects.move", { id: cu(4), event: "pause" });
  await c("objects.move", { id: cu(9), event: "churn" });

  // Buttons on customers: one that changes only the record, one that writes another record.
  const t = (await c("objects.type_get", { name: "customer" })) as {
    name: string;
    title: string;
    plural: string;
    fields: unknown[];
    states: unknown;
    title_field: string;
  };
  await c("objects.type_save", {
    name: t.name,
    title: t.title,
    plural: t.plural,
    fields: t.fields,
    states: t.states,
    title_field: t.title_field,
    actions: [
      {
        name: "pause",
        title: "Pause",
        op: "objects.move",
        input: { id: "{{id}}", event: "pause" },
        states: ["active"],
      },
      {
        name: "note",
        title: "Add a follow-up note",
        op: "objects.create",
        input: { type: "note", fields: { title: "{{fields.name}}" } },
      },
    ],
  });

  const draft = (customer: string, lines: { description: string; qty: number; unit_minor: number }[]) =>
    c("money.invoice_create", { customer, lines }) as Promise<Obj>;
  const lines = [
    { description: "Teeth cleaning, two visits", qty: 2, unit_minor: 120_000 },
    { description: "X-ray", qty: 1, unit_minor: 45_000 },
  ];
  const draftOne = await draft(cu(0), lines);
  const issued = await draft(cu(0), [{ description: "Whitening", qty: 1, unit_minor: 650_000 }]);
  await c("money.invoice_issue", { id: issued.id });
  const paid = await draft(cu(1), lines);
  await c("money.invoice_issue", { id: paid.id });
  await c("money.payment_record", { invoice: paid.id, amount_minor: 285_000, method: "upi" });
  const credited = await draft(cu(0), lines);
  await c("money.invoice_issue", { id: credited.id });
  await c("money.payment_record", { invoice: credited.id, amount_minor: 100_000, method: "upi" });
  await c("money.credit_note_issue", {
    invoice: credited.id,
    reason: "One visit was cancelled",
    taxable_minor: 50_000,
  });
  const part = await draft(cu(2), [
    { description: "Uniform stitching, 40 pieces", qty: 40, unit_minor: 80_000 },
  ]);
  await c("money.invoice_issue", { id: part.id });
  await c("money.payment_record", { invoice: part.id, amount_minor: 1_000_000, method: "bank_transfer" });
  await c("money.expense_record", {
    description: "Dental supplies",
    amount_minor: 450_000,
    category: "office",
    vendor: "Pune Dental Depot",
    spent_on: "2026-12-02",
  });

  const dash = (await c("dashboards.from_template", { template: "money" })) as Obj;
  const customerDash = (await c("dashboards.from_template", { template: "customers" })) as Obj;
  return {
    customers,
    invoices: { draft: draftOne.id, issued: issued.id, paid: paid.id, credited: credited.id, part: part.id },
    dashboard: dash.id,
    customerDash: customerDash.id,
  };
}
