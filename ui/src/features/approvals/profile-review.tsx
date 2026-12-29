import type { Approval, Effort, Shown } from "@/contracts";
import { effortWords } from "@/features/ai/model-pick";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { lazy, Suspense } from "react";
import { Waiting } from "@/kit";
import { ShownList } from "./shown";

const ProfileActions = lazy(() => import("../agents/profile-actions"));
const increase = "Access needs your permission";
const remaining = "Still to do";
const isRemaining = (line: Shown) => !line.written && (line.label === remaining || line.label === increase);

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

export function AccessChanges({ approval }: { approval: Approval }) {
  const rows =
    approval.facts.shown?.filter(
      (line) => !line.written && ["Level", "May use", "Internet for its commands"].includes(line.label),
    ) ?? [];
  return (
    <>
      {rows.map((line) => (
        <span className="block mt-2 wrap-anywhere" key={line.label}>
          <strong>{said(line.label)}</strong>
          {line.before != null && <span className="block line-through">{value(line, line.before)}</span>}
          <span className="block">{value(line, line.text)}</span>
        </span>
      ))}
    </>
  );
}

export function RemainingProfileChanges({ approval }: { approval: Approval }) {
  const steps = approval.facts.shown?.filter(isRemaining);
  if (!steps?.length || !["pending", "approved", "done"].includes(approval.state)) return null;
  const { input, facts, state } = approval;
  const target = facts.object_id;
  const grant = steps.some((line) => line.label === increase);
  const requested = input && typeof input === "object" && "deferred" in input ? input.deferred : [];
  const exact =
    state === "done" &&
    facts.bound &&
    target &&
    input &&
    typeof input === "object" &&
    "id" in input &&
    input.id === target &&
    Array.isArray(requested) &&
    requested.length === steps.filter((line) => line.label === remaining).length &&
    requested.every((step) => ["portrait", "personal_notifications", "further_access"].includes(step)) &&
    new Set(requested).size === requested.length;
  return (
    <div className="mt-3 space-y-2 border-t border-line pt-3 text-sm">
      {exact && target ? (
        <div
          role="group"
          aria-label={t("Finish changes for {name}", {
            name: facts.shown?.find((line) => !line.written && line.label === "Agent")?.text ?? target,
          })}
        >
          <Suspense fallback={<Waiting rows={1} />}>
            <ProfileActions approval={approval} target={target} steps={requested} increase={grant} />
          </Suspense>
        </div>
      ) : (
        <>
          <p className="font-medium">{t("Still to do")}</p>
          <ul className="list-disc space-y-1 ps-5">
            {steps.map(({ text }) => (
              <li key={text}>{said(text)}</li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}
