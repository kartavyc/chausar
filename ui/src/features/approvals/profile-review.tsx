import type { Approval, Effort, Shown } from "@/contracts";
import { effortWords } from "@/features/ai/model-pick";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { ShownList } from "./shown";

const remaining = "Still to do";
const isRemaining = (line: Shown) => !line.written && line.label === remaining;

export const hasRemainingProfileChanges = (a: Pick<Approval, "facts">) =>
  a.facts.shown?.some(isRemaining) ?? false;

function value(line: Shown, text: string) {
  if (!line.written) {
    if (line.label === "Profile note") return said(text);
    if (line.label === "AI account" && !text) return t("Workspace default account");
    if (line.label === "AI model" && !text) return t("Account default");
    if (line.label === "Reasoning effort") {
      if (!text) return t("Default reasoning");
      if (Object.hasOwn(effortWords, text)) return t(effortWords[text as Effort]);
    }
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
      <RemainingProfileChanges approval={approval} />
    </>
  );
}

export function RemainingProfileChanges({ approval }: { approval: Approval }) {
  const steps = approval.facts.shown?.filter(isRemaining);
  if (!steps?.length) return null;
  return (
    <div className="mt-3 rounded-md border border-line px-3 py-2.5 text-sm">
      <p className="font-medium">{t("Still to do")}</p>
      <ul className="list-disc space-y-1 ps-5">
        {steps.map(({ text }) => (
          <li key={text}>{said(text)}</li>
        ))}
      </ul>
    </div>
  );
}
