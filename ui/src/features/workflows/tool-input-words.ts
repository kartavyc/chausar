import type { WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";

export const toolProblem = (p: WorkflowProblem) => /^(tool|input)(\.|$)/.test(p.field ?? "");

export function inputTypeWords(words: string) {
  return words
    .split(" or ")
    .map((word) => t(word))
    .join(t(" or "));
}

export function problemWords(problem: WorkflowProblem): WorkflowProblem {
  let message = said(problem.message);
  let fix = said(problem.fix);
  if (!toolProblem(problem)) return { ...problem, message, fix };
  const mismatch = /^This input needs (.+?), but (.+) gives (.+)\.$/.exec(message);
  const missing = /^"(.+)" is missing\.$/.exec(message);
  if (mismatch) {
    message = t("This input needs {expected}, but {source} gives {actual}.", {
      expected: inputTypeWords(mismatch[1]!),
      source: mismatch[2] === "this value" ? t("this value") : mismatch[2]!,
      actual: inputTypeWords(mismatch[3]!),
    });
  } else if (missing) {
    message = t('"{field}" is missing.', { field: t(missing[1]!) });
  } else {
    message = t(message);
  }
  const fill = "Fill it in or choose a value from an earlier step.";
  const choices = /^Choose one of: (.+)\.$/.exec(fix);
  if (fix.startsWith(fill)) fix = t(fill) + fix.slice(fill.length);
  else if (choices) fix = t("Choose one of these values ({values}).", { values: choices[1]! });
  else fix = t(fix);
  return { ...problem, message, fix };
}
