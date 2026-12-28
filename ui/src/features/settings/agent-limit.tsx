import { useState } from "react";
import type { ServerAgentLimit as Limit } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Load, Section, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { SettingTarget } from "./target";

const readLimit = "agents.server_limit";
const setLimit = "agents.set_server_limit";

export function AgentLimit() {
  const owner = useOwner();
  const supported = useHasAll([readLimit, setLimit]);
  const query = useOp(
    readLimit,
    {},
    { enabled: owner === true && supported, topics: ["settings", "transfers"] },
  );
  if (!owner || !supported) return null;
  const refresh = () => void query.refetch();
  return (
    <SettingTarget name="agent-limit">
      <Section title={t("Agents on this server")}>
        {query.error ? (
          <ErrorNote error={query.error} onRetry={refresh} />
        ) : (
          <Load query={query} rows={2}>
            {(saved) => (
              <Editor
                key={saved.limit ?? "default"}
                saved={saved}
                fetching={query.isFetching}
                refresh={refresh}
              />
            )}
          </Load>
        )}
      </Section>
    </SettingTarget>
  );
}

function Editor({ saved, fetching, refresh }: { saved: Limit; fetching: boolean; refresh: () => void }) {
  const effective = saved.limit ?? saved.default_limit;
  const [draft, edit] = useState<string>();
  const value = draft ?? String(effective);
  const number = Number(value);
  const valid = /^\d+$/.test(value) && number >= 1 && number <= 500;
  const save = useAction(setLimit, {
    quiet: true,
    onSuccess: () => {
      edit(undefined);
      refresh();
      toast(t("Saved"));
    },
  });
  const stale = save.error?.code === "conflict";
  const blocked = save.isPending || fetching || stale;
  const canSave = valid && number !== effective && !blocked;
  const change = (limit: number | null) => save.mutate({ limit, expected_limit: saved.limit ?? null });
  return (
    <form
      className="space-y-3 text-sm"
      onSubmit={(event) => {
        event.preventDefault();
        if (canSave) change(number);
      }}
    >
      <p aria-live="polite">
        {t("{count} of {limit} agent places in use", { count: saved.agent_count, limit: effective })}
      </p>
      <p className="text-fg2">
        {t(
          "The limit includes leads and archived agents in every workspace. Lowering it keeps existing agents and stops new ones when the server is full.",
        )}
      </p>
      <Field label={t("Maximum agents")}>
        <Input
          className="max-w-36"
          type="number"
          min={1}
          max={500}
          step={1}
          value={value}
          onChange={(event) => edit(event.target.value)}
          disabled={save.isPending || stale}
        />
      </Field>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" kind="primary" busy={save.isPending} disabled={!canSave}>
          {t("Save limit")}
        </Button>
        <Button type="button" disabled={blocked || saved.limit == null} onClick={() => change(null)}>
          {t("Reset to default ({limit})", { limit: saved.default_limit })}
        </Button>
      </div>
      {save.error && <ErrorNote error={save.error} onRetry={stale ? refresh : undefined} />}
    </form>
  );
}
