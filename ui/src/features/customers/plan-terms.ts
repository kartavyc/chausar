import type { Every, LineInput, Object as Obj, RecurringInput, Treatment } from "@/contracts";

const cadence: Every[] = ["month", "quarter", "year"];
const treatments: Treatment[] = ["none", "single", "igst", "cgst_sgst", "zero_rated_lut"];

export function editablePlan(plan: Obj, customer: string) {
  return (
    plan.type === "recurring_plan" &&
    plan.fields.customer === customer &&
    !plan.archived &&
    !plan.merged_into &&
    Number.isSafeInteger(plan.version) &&
    plan.version >= 0 &&
    (plan.state === "active" || plan.state === "paused")
  );
}

const asText = (value: unknown) => (typeof value === "string" ? value : "");
const integer = (value: unknown): value is number => typeof value === "number" && Number.isSafeInteger(value);

function planLine(value: unknown) {
  if (!value || typeof value !== "object") return null;
  const { description, unit_minor, qty, discount_bps, tax_bps, service, code } = value as Record<
    string,
    unknown
  >;
  if (
    typeof description !== "string" ||
    !integer(unit_minor) ||
    unit_minor < 0 ||
    !integer(qty) ||
    qty < 1 ||
    qty > 10_000 ||
    (discount_bps != null && !integer(discount_bps)) ||
    (tax_bps != null && !integer(tax_bps)) ||
    (service != null && typeof service !== "string") ||
    (code != null && typeof code !== "string")
  )
    return null;
  return {
    description,
    unit_minor,
    qty,
    discount_bps: discount_bps ?? 0,
    tax_bps: tax_bps ?? 0,
    service,
    code,
  } satisfies LineInput;
}

export function planTerms(plan: Obj, customer: string) {
  if (!editablePlan(plan, customer)) return null;
  const { fields } = plan;
  const every = cadence.find((value) => value === fields.every);
  const tax = treatments.find((value) => value === fields.tax_treatment);
  const currency = asText(fields.currency);
  if (!every || !tax || !/^[A-Z]{3}$/.test(currency) || !Array.isArray(fields.lines) || !fields.lines.length)
    return null;
  if (fields.due_days != null && !integer(fields.due_days)) return null;
  const lines = fields.lines.map(planLine);
  if (!lines.every((line) => line !== null)) return null;
  const starts = asText(fields.starts_on);
  return {
    id: plan.id,
    version: plan.version,
    customer,
    currency,
    title: asText(fields.title) || plan.title,
    every,
    starts_on: starts,
    ends_on: asText(fields.ends_on) || null,
    day: integer(fields.day) ? fields.day : Number(starts.slice(8)),
    due_days: fields.due_days ?? 7,
    service: typeof fields.service === "string" ? fields.service : null,
    tax_treatment: tax,
    lines,
  } satisfies RecurringInput;
}

type Terms = NonNullable<ReturnType<typeof planTerms>>;

// Match Money::exponent so older plans in any stored currency keep their minor units.
function places(currency: string) {
  if (["JPY", "KRW", "VND", "CLP", "ISK", "UGX", "XAF", "XOF"].includes(currency)) return 0;
  return ["BHD", "KWD", "OMR", "JOD", "TND"].includes(currency) ? 3 : 2;
}

function unitText(minor: number, currency: string) {
  const digits = places(currency);
  if (!digits) return String(minor);
  const value = String(minor).padStart(digits + 1, "0");
  return `${value.slice(0, -digits)}.${value.slice(-digits)}`;
}

function readUnit(text: string, currency: string) {
  const value = /^(\d+)(?:\.(\d+))?$/.exec(text.trim());
  const digits = places(currency);
  const fraction = value?.[2] ?? "";
  if (!value || fraction.length > digits) return null;
  const minor = Number(`${value[1]}${fraction.padEnd(digits, "0")}`);
  return Number.isSafeInteger(minor) ? minor : null;
}

export const planDraft = (terms: Terms) => ({
  title: terms.title,
  every: terms.every,
  day: String(terms.day),
  starts: terms.starts_on,
  ends: terms.ends_on ?? "",
  prices: terms.lines.map((line) => unitText(line.unit_minor, terms.currency)),
});

const whole = (value: string) => (/^\d+$/.test(value.trim()) ? Number(value) : NaN);
const calendarDate = (value: string) => {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || value.startsWith("0000")) return false;
  const day = new Date(`${value}T00:00:00Z`);
  return Number.isFinite(+day) && day.toISOString().startsWith(value);
};

export function planEdit(terms: Terms, draft: ReturnType<typeof planDraft>) {
  const title = draft.title.trim();
  if (!title) return { problem: "title" } as const;
  const savedTitle = draft.title === terms.title ? terms.title : title;
  const day = whole(draft.day);
  if (!(day >= 1 && day <= 31)) return { problem: "day" } as const;
  if (!calendarDate(draft.starts) || (draft.ends && (!calendarDate(draft.ends) || draft.ends < draft.starts)))
    return { problem: "dates" } as const;

  const prices = draft.prices.map((price) => readUnit(price, terms.currency));
  if (prices.length !== terms.lines.length || prices.some((price) => price === null))
    return { problem: "prices" } as const;
  const lines = terms.lines.map((line, index) => ({ ...line, unit_minor: prices[index]! }));
  const subtotal = lines.reduce((sum, line) => sum + BigInt(line.qty) * BigInt(line.unit_minor), 0n);
  if (subtotal > BigInt(Number.MAX_SAFE_INTEGER)) return { problem: "total" } as const;
  const ends = draft.ends || null;
  const changed =
    savedTitle !== terms.title ||
    draft.every !== terms.every ||
    day !== terms.day ||
    draft.starts !== terms.starts_on ||
    ends !== terms.ends_on ||
    lines.some((line, index) => line.unit_minor !== terms.lines[index]?.unit_minor);
  const input: RecurringInput = {
    ...terms,
    title: savedTitle,
    every: draft.every,
    day,
    starts_on: draft.starts,
    ends_on: ends,
    lines,
  };
  return { input, changed };
}
