import type { Approval, Effort, Shown } from "@/contracts";
import { effortWords } from "@/features/ai/model-pick";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Link } from "@/shell/router";
import { ShownList } from "./shown";

const remaining = "Still to do";
const isRemaining = (line: Shown) => !line.written && line.label === remaining;

export const hasRemainingProfileChanges = (a: Pick<Approval, "facts">) =>
  a.facts.shown?.some(isRemaining) ?? false;

const backups = "Backup AI accounts, models and reasoning";

function reasoning(text: string) {
  if (!text) return t("Default reasoning");
  return Object.hasOwn(effortWords, text) ? t(effortWords[text as Effort]) : text;
}

function ordered(text: string) {
  if (!text) return t("No backups on this profile");
  return text
    .split("\n")
    .map((row, i) => {
      const fields = row.split(" / ");
      // Preserve the entire row when it contains an ambiguous account or model name.
      if (fields.length !== 3) return `${i + 1}. ${row}`;
      const [account, model, effort] = fields;
      return `${i + 1}. ${account} / ${model || t("Account default")} / ${reasoning(effort!)}`;
    })
    .join("\n");
}

function value(line: Shown, text: string) {
  if (!line.written) {
    if (line.label === "Profile note") return said(text);
    if (line.label === "It may do more than now")
      return text
        .split(", ")
        .map((label) => said(label))
        .join(", ");
    if (line.label === "AI account" && !text) return t("Workspace default account");
    if (line.label === "AI model" && !text) return t("Account default");
    if (line.label === "Reasoning effort") return reasoning(text);
    if (line.label === backups) return ordered(text);
    if (
      line.label === "Tells you about" ||
      line.label === "Internet for its commands" ||
      line.label === "Automatic AI backups"
    )
      return t(text);
    if (line.label === "Level" || (line.label === "May use" && text === "Everything its permissions allow"))
      return t(text);
  }
  return text || t("Empty");
}

export function ProfileReview({ approval }: { approval: Approval }) {
  const values = (approval.facts.shown ?? []).filter((line) => !isRemaining(line));
  return (
    <>
      <ShownList
        shown={values.map((line) => ({
          ...line,
          text: value(line, line.text),
          before: line.before == null || line.before === line.text ? undefined : value(line, line.before),
        }))}
        all
      />
      {values.some((line) => !line.written && line.label === backups) && (
        <p className="mt-2 text-sm text-mute">
          {t("With automatic backups on, Chausar tries these accounts in order before any shared backups.")}
        </p>
      )}
      <RemainingProfileChanges approval={approval} />
    </>
  );
}

export function RemainingProfileChanges({ approval }: { approval: Approval }) {
  const steps = approval.facts.shown?.filter(isRemaining);
  if (!steps?.length || !["pending", "approved", "done"].includes(approval.state)) return null;
  const { input, facts, state } = approval;
  const target = facts.object_id;
  // Only offer navigation for the exact saved target and reviewed actions. Never
  // turn proposal prose into operations, or use the requesting agent as the target.
  const follow =
    state === "done" &&
    facts.bound &&
    target &&
    input &&
    typeof input === "object" &&
    "id" in input &&
    input.id === target &&
    "deferred" in input &&
    Array.isArray(input.deferred) &&
    input.deferred.length === steps.length
      ? input.deferred
      : [];
  const profile = "/agents/" + encodeURIComponent(target ?? "");
  const link = "text-link underline underline-offset-2";
  return (
    <div className="mt-3 rounded-md border border-line px-3 py-2.5 text-sm">
      <p className="font-medium">{t("Still to do")}</p>
      <ul className="list-disc space-y-1 ps-5">
        {steps.map(({ text }) => (
          <li key={text}>{said(text)}</li>
        ))}
      </ul>
      {follow.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1">
          {follow.includes("portrait") && (
            <Link className={link} to={profile + "?tab=details"}>
              {t("Review picture")}
            </Link>
          )}
          {follow.includes("further_access") && (
            <>
              <Link className={link} to={profile + "?tab=may"}>
                {t("What it may do")}
              </Link>
              <Link className={link} to={profile + "?tab=details"}>
                {t("Folders it may use")}
              </Link>
            </>
          )}
        </div>
      )}
    </div>
  );
}
