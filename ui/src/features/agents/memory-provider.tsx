import { useState } from "react";
import { type Agent, type Output, useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, toast } from "@/kit";
import { agentName, cleanText } from "./names";

type Review = Output<"memory.provider">;

export function MemoryProvider({ agent }: { agent: Agent }) {
  const supported = useHasAll(["memory.provider", "memory.set_provider"]);
  const online = useStatus().state === "online";
  const workspace = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  if (!supported || !online || me.error || !me.data?.host_owner || workspace.id !== agent.workspace_id)
    return null;
  return <Provider key={agent.id} agent={agent} />;
}

function Provider({ agent }: { agent: Agent }) {
  const [open, setOpen] = useState(false);
  const review = useOp(
    "memory.provider",
    { agent_id: agent.id },
    {
      topics: ["devices", "workspaces", "memories", "mcp_servers", "agents", "holds", "policies"],
    },
  );
  if (review.error) return <ErrorNote error={review.error} onRetry={() => void review.refetch()} />;
  const data = review.data;
  if (!data) return null;
  const search = data.setting.search;
  const active = data.sources.find((s) => s.revision === search?.source);
  return (
    <section className="my-4 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-line p-4">
      <div className="min-w-0">
        <h2 className="font-medium">{t("Outside memory")}</h2>
        <p className="text-sm text-fg2 wrap-anywhere">
          {!search
            ? t("Off")
            : data.shared || data.recall_off || !active
              ? t("Search paused")
              : cleanText(active.title)}
        </p>
      </div>
      <Button size="sm" onClick={() => setOpen(true)}>
        {search ? t("Manage search") : t("Set up search")}
      </Button>
      {open && (
        <Edit
          agent={agent}
          data={data}
          refreshing={review.isFetching}
          close={() => setOpen(false)}
          reload={() => void review.refetch()}
        />
      )}
    </section>
  );
}

function Edit({
  agent,
  data,
  refreshing,
  close,
  reload,
}: {
  agent: Agent;
  data: Review;
  refreshing: boolean;
  close: () => void;
  reload: () => void;
}) {
  const [start] = useState(data.setting);
  const [selected, select] = useState(start.search?.source);
  const [scope, setScope] = useState(start.search?.scope_id ?? "");
  const [query, setQuery] = useState(start.search?.query ?? "");
  const [only, setOnly] = useState(start.outside_only === true);
  const [review, setReview] = useState(false);
  const save = useAction("memory.set_provider", {
    quiet: true,
    onSuccess: (setting) => {
      toast(setting.search ? t("Memory search saved") : t("Memory search turned off"));
      reload();
      close();
    },
  });
  const source = data.sources.find((s) => s.revision === selected);
  const stale = start.revision !== data.setting.revision || save.error?.code === "conflict";
  const ready = !refreshing && !save.isPending && !stale;
  const valid = ready && source && query.trim() && scope.trim() && !data.shared && !data.recall_off;
  const apply = (enable: boolean) => {
    if (!ready || (enable && (!valid || !review || !source))) return;
    save.mutate({
      agent_id: agent.id,
      revision: start.revision,
      ...(enable && only ? { outside_only: true } : {}),
      search:
        enable && source ? { source: source.revision, scope_id: scope.trim(), query: query.trim() } : null,
    });
  };
  return (
    <Dialog
      open
      title={t("Outside memory for {name}", { name: agentName(agent) })}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        <>
          {start.search && (
            <Button disabled={!ready} onClick={() => apply(false)}>
              {t("Turn off search")}
            </Button>
          )}
          {review && (
            <Button disabled={save.isPending} onClick={() => setReview(false)}>
              {t("Edit")}
            </Button>
          )}
          {!data.shared && !data.recall_off && !!data.sources.length && (
            <Button
              kind="primary"
              busy={save.isPending}
              disabled={!valid}
              onClick={() => (review ? apply(true) : setReview(true))}
            >
              {review ? t("Save automatic search") : t("Review search")}
            </Button>
          )}
        </>
      }
    >
      <div className="grid gap-3 text-sm">
        <p>
          {t(
            "For each new direct request you send here, the agent can repeat one fixed search. Your chat and the agent’s name stay out of the search.",
          )}
        </p>
        <p className="text-fg2">
          {t(
            "The service may keep or charge for each search. Up to three results go to the agent’s AI and may appear in replies. Turning this off stops future searches.",
          )}
        </p>
        {stale && <p role="alert">{t("The settings changed. Close this window and review them again.")}</p>}
        {data.shared ? (
          <p role="status">
            {t("Search is paused while other people have access or invitations to this workspace.")}
          </p>
        ) : data.recall_off ? (
          <p role="status">{t("Increase the recall limit above zero to use outside memory.")}</p>
        ) : !data.sources.length ? (
          <p role="status">
            {t(
              "In Connections, check an HTTPS memory account and classify its scoped search tool as read or fetch. The agent must have access to that tool.",
            )}
          </p>
        ) : (
          !review && (
            <Field label={t("Memory account")}>
              <Select
                value={source?.revision}
                options={data.sources.map((s) => ({
                  value: s.revision,
                  label: cleanText(s.title),
                  hint: s.tool,
                }))}
                onChange={(id) => {
                  if (id !== selected) {
                    select(id);
                    setScope("");
                    setQuery("");
                  }
                }}
              />
            </Field>
          )
        )}
        {selected && !source && <p role="alert">{t("The connection changed. Choose the account again.")}</p>}
        {source && !data.shared && !data.recall_off && (
          <>
            <div className="rounded-lg border border-line p-3 wrap-anywhere" dir="ltr">
              <p className="font-medium">{cleanText(source.title)}</p>
              <p>{source.address}</p>
              <p>{source.tool}</p>
            </div>
            {typeof start.outside_only === "boolean" && (
              <div className="grid gap-1">
                <label className="flex items-start gap-2">
                  <input
                    type="checkbox"
                    className="mt-1"
                    checked={only}
                    disabled={review}
                    onChange={(e) => setOnly(e.target.checked)}
                  />
                  {t("Use only this service for automatic note recall")}
                </label>
                {only && (
                  <p className="text-fg2">
                    {t(
                      "In direct chats, local notes stay out of automatic recall even when this search is paused. Chat history and manual searches are unchanged.",
                    )}
                  </p>
                )}
              </div>
            )}
            {review ? (
              <div>
                <h3 className="font-medium">{t("Exact search sent each time")}</h3>
                <pre dir="ltr" className="mt-2 whitespace-pre-wrap wrap-anywhere">
                  {JSON.stringify({ query: query.trim(), [source.scope]: scope.trim() }, null, 2)}
                </pre>
              </div>
            ) : (
              <>
                <Field label={source.scope === "bank_id" ? t("Memory bank") : t("User ID")}>
                  <Input maxLength={128} value={scope} onChange={(e) => setScope(e.target.value)} />
                </Field>
                <Field
                  label={t("Fixed search words")}
                  hint={t("Leave out passwords, keys and private chat text.")}
                >
                  <Input maxLength={500} value={query} onChange={(e) => setQuery(e.target.value)} />
                </Field>
              </>
            )}
          </>
        )}
        {save.error && <ErrorNote error={save.error} onRetry={reload} />}
      </div>
    </Dialog>
  );
}
