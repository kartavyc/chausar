import { Mail, MessageSquare } from "lucide-react";
import type { Approval, Shown } from "@/contracts";
import { t } from "@/i18n";
import { StateIcon, money } from "@/kit";
import { makesMedia } from "../workflow-media/fields";
import { ShownItem, ShownList } from "./shown";
import { McpBatchReview, mcpBatch } from "./mcp-batch";

// Only the engine can supply these labels. A tool's name, a pasted body
// or a "To" written by an agent never makes a trusted sender.
export function emailKind(a: Approval) {
  const lines = (a.facts.shown ?? []).filter((s) => !s.written);
  const batch = mcpBatch(a);
  if (batch) {
    if (batch.actions.length !== 1) return;
    switch (batch.actions[0]?.name) {
      case "GMAIL_SEND_EMAIL":
      case "OUTLOOK_SEND_EMAIL":
        return "connected";
      case "SLACK_SEND_MESSAGE":
        return "chat";
      default:
        return;
    }
  }
  if (a.effect !== "send") return;
  if (
    a.tool.startsWith("mcp.") &&
    a.facts.connector === "mcp" &&
    ["Server", "MCP action", "Chat channel", "Message"].every((label) => lines.some((s) => s.label === label))
  )
    return "chat";
  if (!lines.some((s) => s.label === "To")) return;
  if (
    ((a.facts.connector === "gmail" && (a.tool === "gmail.send" || a.tool === "inbox.send")) ||
      (a.facts.connector === "mail" && (a.tool === "mail.send" || a.tool === "inbox.send"))) &&
    lines.some((s) => s.label === "From")
  )
    return "direct";
  if (
    a.tool.startsWith("mcp.") &&
    a.facts.connector === "mcp" &&
    lines.some((s) => s.label === "Server") &&
    lines.some((s) => s.label === "Message")
  )
    return "connected";
}

// A direct email review must name both ends. Never substitute the current
// default account, a caller-written label or the draft title for either.
export function incompleteMail(a: Approval) {
  if (
    a.effect !== "send" ||
    !(
      a.tool === "gmail.send" ||
      a.tool === "mail.send" ||
      (a.tool === "inbox.send" && ["gmail", "mail"].includes(a.facts.connector ?? ""))
    )
  )
    return false;
  const has = (label: string) =>
    a.facts.shown?.some(
      (s) => !s.written && s.label === label && s.text.trim() && s.text !== "No account chosen yet",
    );
  if (!has("To") || !has("From") || !a.facts.bound)
    return t("The recipient, sending account or version is missing. Ask for a new email review.");
  return false;
}

const fields = ["Server", "MCP action", "From", "To", "Chat channel", "Cc", "Bcc", "Subject"];
const header = (line: Shown) => !line.written && fields.includes(line.label);

/** Keep all exact checked lines, including the rest of the call and file details.
 * Even a connected server claiming to be Gmail never verifies a From address. */
export function EmailReview({ approval, all }: { approval: Approval; all?: boolean }) {
  const kind = emailKind(approval);
  const lines = approval.facts.shown ?? [];
  if (makesMedia(approval.tool)) {
    // Only omit an exact duplicate of the estimate above. Keep changed
    // values, marked text, warnings and anything the caller wrote.
    const amount = approval.facts.amount;
    const price = amount
      ? money(amount, { exact: true })
      : approval.effect === "spend" && approval.state === "pending"
        ? "Not known before it is made"
        : undefined;
    const review = lines.filter(
      (row) =>
        row.written ||
        row.label !== "Price" ||
        row.text !== price ||
        row.display != null ||
        row.before != null ||
        row.warning != null ||
        row.digest != null,
    );
    return <ShownList shown={review} all={all} tool={approval.tool} />;
  }
  if (!kind) {
    const batch = mcpBatch(approval);
    return batch ? (
      <McpBatchReview batch={batch} all={all} />
    ) : (
      <ShownList shown={lines} all={all} tool={approval.tool} />
    );
  }
  const Icon = kind === "chat" ? MessageSquare : Mail;
  const title =
    kind === "chat"
      ? t("Chat message requested through a connected tool")
      : kind === "direct"
        ? approval.facts.connector === "mail"
          ? t("Email draft")
          : t("Gmail draft")
        : t("Email requested through a connected tool");
  const headers = lines.filter(header).sort((a, b) => fields.indexOf(a.label) - fields.indexOf(b.label));
  const rest = lines.filter((s) => !header(s));
  return (
    <section aria-label={title} className="min-w-0 space-y-2">
      <div className="flex items-center gap-2 text-sm font-medium">
        <Icon size={16} className="shrink-0 text-fg2" aria-hidden />
        {title}
      </div>
      {kind !== "direct" && (
        <p className="flex items-start gap-2 text-sm text-wait-strong">
          <StateIcon tone="needs" />
          {kind === "chat"
            ? t("Check the account and channel in the service before sending.")
            : t("Chausar can’t verify the sending address. Check the account in the service before sending.")}
        </p>
      )}
      <dl className="flex min-w-0 flex-col gap-1.5">
        {headers.map((line, i) => (
          <ShownItem key={i} item={line} all />
        ))}
        {kind !== "chat" && !headers.some((s) => s.label === "Subject" && s.text.trim()) && (
          <div className="text-sm text-mute">
            <dt className="sr-only">{t("Subject")}</dt>
            <dd>{t("No subject")}</dd>
          </div>
        )}
      </dl>
      {rest.length > 0 && (
        <div className="border-t border-line pt-2">
          <ShownList shown={rest} all={all} />
        </div>
      )}
    </section>
  );
}
