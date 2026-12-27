import { type FormEvent, useState } from "react";
import { type Provider, useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input, Load, Section, Select } from "@/kit";
import { useOwner } from "@/shell/role";

const key = "permissions.automatic_review";
type Reviewer = { provider_id: string; model: string };
type Settings = { reviewers: Reviewer[]; daily_limit_cents: number };
type ReviewProvider = Provider & { approval_review_models?: string[] };
const id = (r: Reviewer) => JSON.stringify([r.provider_id, r.model]);

function settings(value: unknown): Settings | null {
  if (value == null || typeof value !== "object") return null;
  const saved = value as Partial<Settings>;
  if (
    !Array.isArray(saved.reviewers) ||
    saved.reviewers.length < 1 ||
    saved.reviewers.length > 3 ||
    !saved.reviewers.every((r) => typeof r?.provider_id === "string" && typeof r?.model === "string") ||
    typeof saved.daily_limit_cents !== "number"
  )
    return null;
  return { reviewers: saved.reviewers, daily_limit_cents: saved.daily_limit_cents };
}

export function AutomaticReview({ providers }: { providers: ReviewProvider[] }) {
  const owner = useOwner();
  const supported = useHasAll(["settings.get", "settings.set"]);
  const query = useOp("settings.get", { key }, { enabled: !!owner && supported, topics: ["settings"] });
  if (!owner || !supported) return null;
  return (
    <Section title={t("Automatic approval review")}>
      <p className="text-sm text-fg2">
        {t(
          "Adds a review before permitted file writes and folder creation by agents and workflows on this engine. Models see the kind of change and basic safety flags. Existing permissions still apply.",
        )}
      </p>
      <p className="text-sm text-fg2">
        {t(
          "Backups are tried in order when a model is unavailable. A request for your approval ends the review.",
        )}
      </p>
      <Load query={query}>
        {(value) => (
          <ReviewForm
            key={JSON.stringify(value)}
            active={value !== null}
            saved={settings(value)}
            providers={providers}
            refresh={() => query.refetch()}
          />
        )}
      </Load>
    </Section>
  );
}

function ReviewForm({
  active,
  saved,
  providers,
  refresh,
}: {
  active: boolean;
  saved: Settings | null;
  providers: ReviewProvider[];
  refresh: () => Promise<unknown>;
}) {
  const available = providers.flatMap((p) =>
    (p.approval_review_models ?? []).map((model) => ({
      reviewer: { provider_id: p.id, model },
      label: `${p.name} · ${p.models.find((m) => m.id === model)?.name || model}`,
    })),
  );
  const [choices, setChoices] = useState<(Reviewer | null)[]>(saved?.reviewers ?? [null]);
  const [limit, setLimit] = useState(saved ? (saved.daily_limit_cents / 100).toFixed(2) : "");
  const save = useAction("settings.set", { onSuccess: () => void refresh() });
  const selected = choices.filter((r): r is Reviewer => r !== null);
  const cents = Math.round(Number(limit) * 100);
  const valid =
    selected.length === choices.length &&
    new Set(selected.map(id)).size === choices.length &&
    /^\d+(\.\d{1,2})?$/.test(limit) &&
    cents >= 1 &&
    cents <= 1000;
  function submit(event: FormEvent) {
    event.preventDefault();
    if (valid && !save.isPending) {
      save.mutate({ key, value: { reviewers: selected, daily_limit_cents: cents } });
    }
  }
  return (
    <form className="grid gap-3 py-2" onSubmit={submit}>
      <p className="text-sm text-fg2">
        {active
          ? saved
            ? t("Automatic approval review is on.")
            : t("Review settings need attention.")
          : t("Automatic approval review is off.")}
      </p>
      {!available.length && (
        <p className="text-sm text-fg2">{t("Connect a supported AI model to set up reviews.")}</p>
      )}
      {choices.map((reviewer, i) => {
        const value = reviewer && id(reviewer);
        const options = available.map((r) => ({
          value: id(r.reviewer),
          label: r.label,
          disabled: choices.some((other, at) => at !== i && other !== null && id(other) === id(r.reviewer)),
        }));
        if (reviewer && value && !options.some((o) => o.value === value)) {
          options.push({
            value,
            label: t("{model} (unavailable)", { model: reviewer.model }),
            disabled: true,
          });
        }
        const label = i === 0 ? t("Primary review model") : t("Backup review model {n}", { n: i });
        return (
          <div className="flex flex-wrap items-end gap-2" key={i}>
            <Field label={label} className="min-w-44 flex-1">
              <Select
                value={value}
                options={options}
                disabled={save.isPending || options.length === 0}
                onChange={(v) =>
                  setChoices(
                    choices.map((r, at) =>
                      at === i ? available.find((a) => id(a.reviewer) === v)!.reviewer : r,
                    ),
                  )
                }
              />
            </Field>
            {i > 0 && (
              <>
                <Button
                  type="button"
                  size="sm"
                  disabled={save.isPending}
                  aria-label={t("Move review model {n} up", { n: i + 1 })}
                  onClick={() => {
                    const next = [...choices];
                    [next[i - 1], next[i]] = [next[i]!, next[i - 1]!];
                    setChoices(next);
                  }}
                >
                  {t("Move up")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  disabled={save.isPending}
                  aria-label={t("Remove backup review model {n}", { n: i })}
                  onClick={() => setChoices(choices.filter((_, at) => at !== i))}
                >
                  {t("Remove")}
                </Button>
              </>
            )}
          </div>
        );
      })}
      <div>
        <Button
          type="button"
          disabled={save.isPending || choices.length === 3 || selected.length >= available.length}
          onClick={() => setChoices([...choices, null])}
        >
          {t("Add backup review model")}
        </Button>
      </div>
      <Field
        label={t("Daily spending cap in US dollars")}
        hint={t("From $0.01 to $10.00. The limit resets at midnight UTC.")}
        className="max-w-64"
      >
        <Input value={limit} inputMode="decimal" onChange={(e) => setLimit(e.target.value)} />
      </Field>
      <div className="flex flex-wrap gap-2">
        <Button kind="primary" type="submit" disabled={!valid} busy={save.isPending}>
          {t("Save automatic review")}
        </Button>
        {active && (
          <Button type="button" disabled={save.isPending} onClick={() => save.mutate({ key, value: null })}>
            {t("Turn off automatic review")}
          </Button>
        )}
      </div>
    </form>
  );
}
