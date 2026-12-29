import { Minus, Plus } from "lucide-react";
import { useState } from "react";
import type { HookFilter } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, Input, Select } from "@/kit";
import { filterNumber } from "./hook-example";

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
      {rules.length > 0 && (
        <details className="text-sm text-mute">
          <summary className="cursor-pointer">{t("How to match a field")}</summary>
          <p className="mt-2">
            {t(
              "For two items, choose Number and enter 2. Text matches only the quoted value “2”. Null needs a field that is present but has no value.",
            )}
          </p>
          <p className="mt-2">
            {t(
              "Use data.city for a nested field or /items/0/name for the first item. In a JSON Pointer, write ~1 for / and ~0 for ~. For example, /price~1unit reads the field price/unit.",
            )}
          </p>
        </details>
      )}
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
        <FilterRow
          key={i}
          rule={r}
          change={(row) => edit(i, row)}
          remove={() => change(rules.filter((_, n) => n !== i))}
        />
      ))}
    </div>
  );
}

type Kind = "text" | "number" | "true" | "false" | "null";

function FilterRow({
  rule,
  change,
  remove,
}: {
  rule: HookFilter;
  change: (r: HookFilter) => void;
  remove: () => void;
}) {
  // Preserve partial input like "-" and "2." while typing. An incomplete number must
  // invalidate the draft, never silently keep a previously valid number or become null.
  const [typing, setTyping] = useState<{ rule: HookFilter; raw: string }>();
  const raw = typing?.rule === rule ? typing.raw : undefined;
  const { path, equals } = rule;
  const kind: Kind =
    raw !== undefined || typeof equals === "number"
      ? "number"
      : typeof equals === "string"
        ? "text"
        : equals === null
          ? "null"
          : equals
            ? "true"
            : "false";
  function update(next: HookFilter, number?: string) {
    setTyping(number === undefined ? undefined : { rule: next, raw: number });
    change(next);
  }
  function numeric(value: string) {
    update({ path, equals: filterNumber(value) ?? "" }, value);
  }
  function choose(next: Kind) {
    if (next === "number")
      numeric(typeof equals === "string" && filterNumber(equals) !== undefined ? equals : "");
    else
      update({
        path,
        equals: next === "text" ? (raw ?? String(equals)) : next === "null" ? null : next === "true",
      });
  }
  return (
    <div className="@container">
      <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] items-end gap-2 @min-[25rem]:grid-cols-[minmax(0,1fr)_7rem_minmax(0,1fr)_auto]">
        <Field label={t("Event field")} className="col-span-2 min-w-0 @min-[25rem]:col-span-1">
          <Input
            className="scroll-my-5"
            placeholder="data.city"
            value={path}
            onChange={(e) => update({ ...rule, path: e.target.value }, raw)}
          />
        </Field>
        <Field label={t("Match as")} className="min-w-0">
          <Select<Kind>
            value={kind}
            onChange={choose}
            options={[
              { value: "text", label: t("Text") },
              { value: "number", label: t("Number") },
              { value: "true", label: t("Yes (true)") },
              { value: "false", label: t("No (false)") },
              { value: "null", label: t("Empty (null)") },
            ]}
          />
        </Field>
        {kind === "text" ? (
          <Field label={t("Matches text")} className="min-w-0">
            <Input
              className="scroll-my-5"
              placeholder={path === "type" ? "order.created" : t("Bengaluru")}
              value={String(equals)}
              onChange={(e) => update({ path, equals: e.target.value })}
            />
          </Field>
        ) : kind === "number" ? (
          <Field label={t("Matches number")} className="min-w-0">
            <Input
              className="scroll-my-5"
              inputMode="decimal"
              placeholder="2"
              value={raw ?? String(equals)}
              onChange={(e) => numeric(e.target.value)}
            />
          </Field>
        ) : (
          <code className="self-end leading-8">{JSON.stringify(equals)}</code>
        )}
        <Button
          className="col-start-3 row-start-1 @min-[25rem]:col-start-4"
          icon={Minus}
          aria-label={t("Remove filter")}
          onClick={remove}
        />
      </div>
      {kind === "number" && raw && equals === "" && (
        <p className="mt-1 text-sm text-fail">{t("Enter a number such as 2 or 2.5.")}</p>
      )}
    </div>
  );
}
