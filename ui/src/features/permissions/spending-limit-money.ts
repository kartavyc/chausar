import type { Money } from "@/contracts";
import { locale } from "@/i18n";
import { minorDigits } from "@/kit/format";

/** Split the integer as text so even the largest safe amount keeps every minor unit. */
export function spendingAmountText({ minor, currency }: Money): string {
  const places = minorDigits(currency);
  const digits = String(Math.abs(minor)).padStart(places + 1, "0");
  const amount = places ? `${digits.slice(0, -places)}.${digits.slice(-places)}` : digits;
  return minor < 0 ? `-${amount}` : amount;
}

export function parseSpendingAmount(text: string, currency: string): Money | null {
  const parts = /^(\d*)(?:\.(\d+))?$/.exec(text.trim());
  const places = minorDigits(currency);
  const fraction = parts?.[2] ?? "";
  if (!parts || fraction.length > places) return null;
  const minor = Number(parts[1] + fraction.padEnd(places, "0"));
  return Number.isSafeInteger(minor) && minor > 0 ? { minor, currency } : null;
}

export function formatSpendingAmount(amount: Money): string {
  const [whole, fraction] = spendingAmountText(amount).split(".");
  return new Intl.NumberFormat(locale(), {
    style: "currency",
    currency: amount.currency,
    currencyDisplay: "code",
  })
    .formatToParts(Number(whole))
    .map((part) => (part.type === "fraction" ? fraction : part.value))
    .join("");
}
