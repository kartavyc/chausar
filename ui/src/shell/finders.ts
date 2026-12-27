/**
 * What search finds that no single area lists as its own: the people in the business and its
 * money papers, through `objects.query`. Areas add theirs in their `find` (see feature.ts).
 */
import { FileText, type LucideIcon, Receipt, Users } from "lucide-react";
import { type Finder, finder } from "./feature";

const record = (type: string, title: string, to: (id: string) => string) =>
  finder({
    title,
    op: "objects.query",
    input: (text) => ({ type, search: text, limit: 6 }),
    hits: (out) => (out.rows ?? []).map((r) => ({ id: r.id, title: r.title, to: to(r.id) })),
  });

export const finders: (Finder & { icon: LucideIcon })[] = [
  { ...record("person", "People", (id) => `/customers?panel=customer:${id}`), icon: Users },
  { ...record("invoice", "Invoices", (id) => `/money?panel=invoice:${id}`), icon: FileText },
  { ...record("offer", "Offers", () => "/money"), icon: Receipt },
  { ...record("order", "Orders", () => "/money"), icon: Receipt },
  { ...record("expense", "Expenses", () => "/money"), icon: Receipt },
];
