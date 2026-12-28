import type { Approval, Shown } from "@/contracts";
import { t } from "@/i18n";
import { ShownList } from "./shown";

type Request = Pick<Approval, "tool" | "effect" | "facts">;
type Action = { name: string; lines: Shown[] };

// Group the engine's bound rows only. Neither the caller's raw arguments nor
// labels it supplied can introduce an action or claim an account.
export function mcpBatch(request: Request) {
  const { tool, effect, facts } = request;
  const lines = facts.shown ?? [];
  if (
    !tool.startsWith("mcp.") ||
    effect !== "admin" ||
    facts.connector !== "mcp" ||
    !facts.bound ||
    !facts.object_id ||
    lines[0]?.written ||
    lines[0]?.label !== "Server" ||
    lines[1]?.written ||
    lines[1]?.label !== "MCP action" ||
    !lines[1].digest ||
    lines[1].text !== "COMPOSIO_MULTI_EXECUTE_TOOL"
  )
    return;
  const common: Shown[] = [];
  const actions: Action[] = [];
  let group = common;
  for (const line of lines) {
    if (!line.written && line.label === "Batch action") {
      group = [];
      actions.push({ name: line.text, lines: group });
    } else if (!line.written && ["MCP address", "Local MCP program"].includes(line.label)) {
      group = common;
    }
    group.push(line);
  }
  if (!actions.length || actions.length > 12) return;
  return { common, actions };
}

export function actionName(name: string) {
  switch (name) {
    case "GMAIL_SEND_EMAIL":
      return t("Send email through Gmail");
    case "OUTLOOK_SEND_EMAIL":
      return t("Send email through Outlook");
    case "SLACK_SEND_MESSAGE":
      return t("Send a Slack message");
    case "TWITTER_CREATION_OF_A_POST":
      return t("Publish a post on X");
    default:
      return name;
  }
}

export function McpBatchReview({
  batch,
  all,
}: {
  batch: NonNullable<ReturnType<typeof mcpBatch>>;
  all?: boolean;
}) {
  const { common, actions } = batch;
  return (
    <section aria-label={t("Connected tool actions")} className="flex min-w-0 flex-col gap-3">
      <p className="text-sm font-medium">
        {actions.length === 1
          ? t("Check the account before publishing this post.")
          : t("One decision covers all {n} actions. Check the accounts and destinations in each service.", {
              n: actions.length,
            })}
      </p>
      <ShownList shown={common} all={all} />
      <ol className="flex min-w-0 flex-col gap-3">
        {actions.map(({ name, lines }, i) => (
          <li key={i} className="min-w-0 rounded-lg border border-line p-2">
            <h4 className="mb-2 wrap-anywhere font-medium">
              {t("{number} of {total} · {action}", {
                number: i + 1,
                total: actions.length,
                action: actionName(name),
              })}
            </h4>
            <ShownList shown={lines} all={all} />
          </li>
        ))}
      </ol>
    </section>
  );
}
