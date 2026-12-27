import type { Press, ViewField } from "./spec";

// Refuse the whole form if an old or imported spec would lose a field. The engine
// applies the same checks to new views before adding them to a conversation.
export const sensitive = (text: string) => {
  const lower = text.toLowerCase();
  if (/पासवर्ड|ओटीपी|गुप्त कुंजी|कार्ड नंबर|सीवीवी/.test(lower)) return true;
  const words = lower.split(/[^\p{L}\p{N}]+/u);
  return (
    words.some((word) => /^(otp|cvv|cvc|token)$/.test(word)) ||
    /password|passwd|passcode|passphrase|onetimecode|verificationcode|loginpin|bankpin|cardpin|atmpin|upipin|pincodefor|cardnumber|creditcard|debitcard|apikey|accesstoken|authtoken|refreshtoken|privatekey|accesskey|secret|recoveryphrase|seedphrase|otpcode|enterotp|yourotp|^(otp|cvv|cvc|pin)$/.test(
      words.join(""),
    )
  );
};

export function validForm(label: string, fields: ViewField[], submit: Press) {
  if (!label.trim() || sensitive(label) || !fields.length || fields.length > 50) return false;
  const used = new Set(Object.keys(submit.input).map((key) => key.trim().toLowerCase()));
  return fields.every((field) => {
    const { name, kind, options, value } = field;
    const key = name.trim().toLowerCase();
    if (
      !key ||
      name !== name.trim() ||
      !field.label.trim() ||
      used.has(key) ||
      ["__proto__", "prototype", "constructor"].includes(key)
    )
      return false;
    used.add(key);
    const defaults = Array.isArray(value) ? value : [value];
    if (
      [name, field.label, field.hint, ...options, ...defaults].some(
        (v) => typeof v === "string" && sensitive(v),
      )
    )
      return false;
    if (kind === "select" || kind === "multi_select") {
      if (
        !options.length ||
        options.some((v) => !v.trim()) ||
        new Set(options.map((o) => o.trim())).size !== options.length
      )
        return false;
    }
    if (value == null) return true;
    if (kind === "checkbox") return typeof value === "boolean";
    if (kind === "multi_select")
      return Array.isArray(value) && value.every((v) => typeof v === "string" && options.includes(v));
    if (kind === "select") return typeof value === "string" && (value === "" || options.includes(value));
    if (kind === "number")
      return (typeof value === "string" || typeof value === "number") && Number.isFinite(Number(value));
    return typeof value === "string" || typeof value === "number";
  });
}
