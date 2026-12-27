/**
 * Where a record opens, from its id alone: records carry the first letters of their type
 * (`invo_`, `cust_`), the rest their own prefix (`apr_`, `tsk_`). What has no panel of its own opens
 * in the plain record panel.
 */
export type Place =
  { panel: string; id: string; to?: undefined } | { panel?: undefined; id?: undefined; to: string };

const PANELS: [string, string][] = [
  ["invo_", "invoice"],
  ["cust_", "customer"],
  ["apr_", "approval"],
  ["tsk_", "task"],
  ["run_", "run"],
];

export function recordPlace(id: string): Place {
  for (const [prefix, panel] of PANELS) if (id.startsWith(prefix)) return { panel, id };
  if (id.startsWith("wch_")) return { to: "/settings/watching" };
  if (id.startsWith("thr_")) return { to: "/inbox" };
  if (id.startsWith("wfr_")) return { to: "/workflows" };
  return { panel: "record", id };
}
