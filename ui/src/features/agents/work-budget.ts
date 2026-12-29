import { t } from "@/i18n";
import { cost, count } from "@/kit/format";

// The operation takes a Rust u32. Reject fractional, rounded and exponential
// input before asking an owner to confirm an extension.
export function validCallLimit(text: string, used = 0) {
  const raw = text.trim();
  return /^\d+$/.test(raw) && Number(raw) > used && Number(raw) <= 4_294_967_295;
}

export function workCost(used: { cost_micros?: number; cost_complete?: boolean | null }) {
  if (used.cost_complete === true && used.cost_micros != null) return cost(used.cost_micros);
  if (!used.cost_micros) return t("cost not known");
  return t("{cost} and some turns whose cost is not known", { cost: cost(used.cost_micros) });
}

export function callProgress(total: number, limit?: number | null) {
  return limit == null ? count(total) : t("{used} of {limit}", { used: count(total), limit: count(limit) });
}
