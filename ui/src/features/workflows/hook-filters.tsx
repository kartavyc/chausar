import { Minus, Plus } from "lucide-react";
import type { HookFilter } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";

export function HookFilters({
  rules,
  change,
}: {
  rules: HookFilter[];
  change: (rules: HookFilter[]) => void;
}) {
  const edit = (i: number, row: HookFilter) => change(rules.map((r, n) => (n === i ? row : r)));
  return (
    <div
      className="flex flex-col gap-2"
      onFocus={(e) => {
        // Showing an additional filter may leave the focused field tucked under the dialog's footer.
        if (e.target instanceof HTMLInputElement) e.target.scrollIntoView({ block: "nearest" });
      }}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-medium">{t("Event filters")}</span>
        {rules.length < 16 && (
          <Button
            size="sm"
            icon={Plus}
            onClick={() => change([...rules, { path: rules.length ? "" : "type", equals: "" }])}
          >
            {t("Add filter")}
          </Button>
        )}
      </div>
      <p className="text-sm text-mute">
        {rules.length
          ? t("Every field must match exactly, including capital letters. Use dots for nested fields.")
          : t("All verified events can start this routine.")}
      </p>
      <details className="text-sm text-mute">
        <summary className="cursor-pointer">{t("Standard Webhooks and GitHub setup")}</summary>
        <p className="mt-2">
          {t(
            "For Standard Webhooks, choose “Signs each call”. Send webhook-id, webhook-timestamp and webhook-signature together. You can also use all three svix- headers.",
          )}
        </p>
        <p className="mt-2">
          {t(
            "Use a unique ID and a Unix timestamp in seconds within five minutes of now. Sign id.timestamp.body with HMAC-SHA256 and send v1, followed by the Base64 signature.",
          )}
        </p>
        <p className="mt-2">
          {t(
            "For GitHub, choose “Signs the content”. To catch failed checks on main, match repository to owner/project, branch to main and result to failure.",
          )}
        </p>
        <p className="mt-2">
          {t(
            "Use event for pull_request or workflow_run, pull_request for the number, workflow for the name or path and trigger for what started the run. A pull request uses its source branch.",
          )}
        </p>
      </details>
      {rules.map((r, i) => (
        <div key={i} className="grid grid-cols-[1fr_1fr_auto] items-end gap-2">
          <Field label={t("Event field")}>
            <Input
              className="scroll-my-5"
              placeholder="data.city"
              value={r.path}
              onChange={(e) => edit(i, { ...r, path: e.target.value })}
            />
          </Field>
          <Field label={t("Matches text")}>
            <Input
              className="scroll-my-5"
              placeholder={r.path === "type" ? "order.created" : t("Bengaluru")}
              value={r.equals}
              onChange={(e) => edit(i, { ...r, equals: e.target.value })}
            />
          </Field>
          <Button
            icon={Minus}
            aria-label={t("Remove filter")}
            onClick={() => change(rules.filter((_, n) => n !== i))}
          />
        </div>
      ))}
    </div>
  );
}
