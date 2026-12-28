import type { Approval, Facts } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Field, Input, Textarea } from "@/kit";

type InputValues = Record<string, unknown>;
type MessageField = { key: string; label: string; size?: number };

const mail = ["to", "toEmail", "to_email", "recipientEmail", "recipient_email", "recipient", "recipients"];
const chat = ["channel", "channelId", "channel_id"];
const bodies = ["text", "body", "content", "message", "messageBody", "message_body"];

export const connectedSend = (a: Approval) => a.tool.startsWith("mcp.") && a.effect === "send";

// Only the engine declares editable keys. No matching by value, translated
// label, tool suffix, or a line marked as written by the requester.
export function messageFields(a: Approval, input: InputValues) {
  const f = a.facts;
  if (!connectedSend(a) || f.connector !== "mcp" || f.effect !== "send" || !f.bound || !f.object_id) return;
  if (f.recipient || f.recipients?.length || f.account || f.place) return;
  const lines = f.shown?.filter((s) => !s.written) ?? [];
  const single = (label: string) => {
    const matches = lines.filter((s) => s.label === label);
    return matches.length === 1 ? matches[0] : undefined;
  };
  const action = single("MCP action");
  const server = single("Server")?.text;
  const keys = single("Message fields")?.text.split(", ");
  if (!action?.digest || !server || !keys || new Set(keys).size !== keys.length) return;
  const channel = Boolean(single("Chat channel"));
  const fields: MessageField[] = [];
  function take(label: string, names: string[], list = false) {
    const key = keys?.[fields.length];
    const row = single(label);
    if (!key || !row || !names.includes(key) || !Object.hasOwn(input, key)) return false;
    const value = input[key];
    if (Array.isArray(value)) {
      if (
        !list ||
        !value.length ||
        !value.every((v) => typeof v === "string") ||
        value.join(", ") !== row.text
      )
        return false;
      fields.push({ label, key, size: value.length });
    } else {
      if (typeof value !== "string" || value !== row.text) return false;
      fields.push({ label, key });
    }
    return true;
  }
  if (
    [...mail, ...chat].filter((k) => Object.hasOwn(input, k)).length !== 1 ||
    bodies.filter((k) => Object.hasOwn(input, k)).length !== 1
  )
    return;
  if (channel) {
    if (!take("Chat channel", chat) || ["cc", "bcc", "subject"].some((key) => Object.hasOwn(input, key)))
      return;
  } else {
    if (!take("To", mail, true)) return;
    for (const [key, label] of [
      ["cc", "Cc"],
      ["bcc", "Bcc"],
      ["subject", "Subject"],
    ] as const) {
      const value = input[key];
      if (key !== "subject" && Array.isArray(value) && !value.length) continue;
      if (Object.hasOwn(input, key) && !take(label, [key], key !== "subject")) return;
    }
  }
  if (!take("Message", bodies) || keys.length !== fields.length) return;
  const roles = ["To", "Chat channel", "Cc", "Bcc", "Subject", "Message", "From"];
  if (lines.filter((row) => roles.includes(row.label)).length !== fields.length) return;
  return { fields, server, action: action.text, binding: action.digest };
}

export function sameMessageReview(a: Approval, original: InputValues, input: InputValues, facts: Facts) {
  const before = messageFields(a, original);
  const after = messageFields({ ...a, facts }, input);
  if (
    !before ||
    !after ||
    before.server !== after.server ||
    before.binding !== after.binding ||
    before.action !== after.action ||
    a.facts.object_id !== facts.object_id ||
    a.facts.content !== facts.content ||
    before.fields.length !== after.fields.length
  )
    return false;
  const editable = new Set(before.fields.map((field) => field.key));
  return (
    before.fields.every(({ key, label, size }, i) => {
      const next = after.fields[i];
      return next?.key === key && next.label === label && next.size === size;
    }) &&
    Object.keys(original).length === Object.keys(input).length &&
    Object.keys(original).every(
      (key) => editable.has(key) || (Object.hasOwn(input, key) && input[key] === original[key]),
    )
  );
}

export function EditMessage({
  fields,
  input,
  onChange,
  disabled,
}: {
  fields: MessageField[];
  input: InputValues;
  onChange: (input: InputValues) => void;
  disabled?: boolean;
}) {
  return fields.map(({ key, label }) => {
    const value = input[key];
    const change = (next: string | string[]) => onChange({ ...input, [key]: next });
    if (Array.isArray(value))
      return value.map((address, i) => (
        <Field key={key + i} label={t("{field} {number}", { field: said(label), number: i + 1 })}>
          <Input
            disabled={disabled}
            value={address}
            onChange={(e) => change(value.with(i, e.target.value))}
          />
        </Field>
      ));
    return (
      <Field key={key} label={said(label)}>
        {label === "Message" ? (
          <Textarea
            disabled={disabled}
            rows={5}
            value={String(value)}
            onChange={(e) => change(e.target.value)}
          />
        ) : (
          <Input disabled={disabled} value={String(value)} onChange={(e) => change(e.target.value)} />
        )}
      </Field>
    );
  });
}
