import { Plus } from "lucide-react";
import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { agentName, cleanName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t, tn } from "@/i18n";
import { Button, Dialog, Field, Input, Select } from "@/kit";
import { useMay } from "@/shell/role";
import { MakeProfile } from "./profiles";

/** Profiles can have identical names, including a personal one called Shared.
 * Disambiguate those everywhere, even when there's no shared profile yet. */
export function useTabProfiles() {
  const query = useOp("browser.profiles", {}, { topics: ["browser_profiles"] });
  const { byId } = useAgents();
  const profiles = query.data ?? [];
  const shared = profiles.find((p) => p.kind === "shared");
  const sharedLabel = t("Shared");
  const items = [
    { value: shared?.id ?? "shared", label: sharedLabel },
    ...profiles
      .filter((p) => p.kind === "named" || p.kind === "agent")
      .map((p) => ({
        value: p.id,
        label:
          p.kind === "agent" && p.agent_id && p.name === "Agent " + p.agent_id
            ? agentName(byId.get(p.agent_id), { always: true })
            : cleanName(p.name) || t("Unnamed profile"),
      })),
  ];
  const names = new Set<string>();
  const repeated = new Set<string>();
  for (const item of items) {
    if (names.has(item.label)) repeated.add(item.label);
    names.add(item.label);
  }
  const options = items.map((x) =>
    repeated.has(x.label) && x.value !== "shared" ? { ...x, label: x.label + " · " + x.value.slice(-6) } : x,
  );
  const labels = new Map(options.map((x) => [x.value, x.label]));
  return {
    query,
    options,
    shared: shared?.id,
    label: (id: string) => labels.get(id) ?? t("Profile unavailable"),
  };
}

export function NewTab({
  initial,
  profiles,
  done,
}: {
  initial: string;
  profiles: ReturnType<typeof useTabProfiles>;
  done: (id?: string) => void;
}) {
  const [making, setMaking] = useState(false);
  const [chosen, choose] = useState(initial);
  const [address, setAddress] = useState("");
  const mayMake = useMay("browser.profile_create");
  const open = useAction("browser.open", { quiet: true });
  const { query, options, shared } = profiles;
  const value = chosen || shared || "shared";
  const selected = query.data?.find((p) => p.id === value);
  const missing = !selected && value !== "shared";
  const busy = open.isPending;
  const invalid = missing || !query.isSuccess || busy || !address.trim();
  const count = selected?.agents?.length ?? 0;
  const audience = missing
    ? null
    : selected?.kind === "agent"
      ? t("One agent's own")
      : selected?.kind === "named"
        ? count
          ? tn(count, "1 agent may use it", "{n} agents may use it")
          : t("No agents may use it")
        : t("Shared by all agents");
  if (making)
    return (
      <MakeProfile
        close={() => setMaking(false)}
        onMade={(id) => {
          choose(id);
          void query.refetch();
        }}
      />
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o) done();
      }}
      title={t("New tab")}
      about={t("Each profile keeps its own sign-ins. Choose the one for this page.")}
      actions={
        <>
          <Button disabled={busy} onClick={() => done()}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" type="submit" form="browser-open" disabled={invalid} busy={busy}>
            {t("Open tab")}
          </Button>
        </>
      }
    >
      <form
        id="browser-open"
        className="flex min-w-0 flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (invalid) return;
          open.mutate({ url: address.trim(), profile: selected?.id }, { onSuccess: (tab) => done(tab.id) });
        }}
      >
        <Field label={t("Address")} error={open.error?.message}>
          <Input
            autoFocus
            autoComplete="off"
            spellCheck={false}
            value={address}
            disabled={busy}
            onChange={(e) => {
              setAddress(e.target.value);
              if (open.error) open.reset();
            }}
          />
        </Field>
        <Field
          label={t("Browser profile")}
          hint={
            audience && (
              <>
                {audience}
                {selected?.network_proxy ? " · " + t("Company network") : null}
              </>
            )
          }
          error={
            query.error?.message ??
            (missing && query.isSuccess && !query.isFetching ? t("Choose an available profile.") : null)
          }
        >
          <Select
            value={missing ? null : value}
            options={options}
            onChange={(id) => {
              choose(id);
              if (open.error) open.reset();
            }}
            disabled={busy || !query.isSuccess}
          />
        </Field>
        <div className="flex items-center justify-between">
          {mayMake && (
            <Button kind="ghost" size="sm" icon={Plus} onClick={() => setMaking(true)} disabled={busy}>
              {t("New profile")}
            </Button>
          )}
          {query.isError && <Button onClick={() => void query.refetch()}>{t("Retry")}</Button>}
        </div>
      </form>
    </Dialog>
  );
}
