import { t } from "@/i18n";

export const taskStepLimit = 40;

/** One step per line. A number or bullet the person typed is not repeated. */
export function stepLines(text: string) {
  return text
    .split("\n")
    .map((line) => line.replace(/^\s*(?:\d{1,3}[.)]|[-*•])(?=\s|$)/, "").trim())
    .filter(Boolean);
}

/** The exact words the owner reviews, and the only thing that is saved. */
export function taskLesson({
  goal,
  example,
  steps,
  result,
}: {
  goal: string;
  example: string;
  steps: string[];
  result: string;
}) {
  const part = (heading: string, text: string) => (text.trim() ? [heading, text.trim(), ""] : []);
  return [
    ...part(t("Goal"), goal),
    ...part(t("Example"), example),
    t("Steps"),
    ...steps.map((step, i) => i + 1 + ". " + step),
    "",
    ...part(t("Expected result"), result),
    t(
      "The example is only an illustration. If something differs or is missing, stop and ask. This lesson gives no extra access. Usual approvals still apply.",
    ),
  ].join("\n");
}
