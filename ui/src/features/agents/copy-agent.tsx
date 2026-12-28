import { CalendarClock, ShieldCheck } from "lucide-react";
import { useEffect, useRef, useState, type RefObject } from "react";
import type { Agent, BrowserProfileGrant, RoutineRow } from "@/contracts";
import {
  asError,
  EngineError,
  useAction,
  useCall,
  useHas,
  useHasAll,
  useOperations,
  useWorkspace,
} from "@/engine";
import { CheckInSummary } from "@/features/routines/check-in-ai";
import { whenOf } from "@/features/routines/words";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Waiting, toast } from "@/kit";
import { useAgentAccess, useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { agentName, cleanName } from "./names";
import { allowsTool } from "./tool-access";
import { useAgents } from "./use-agents";
import { autonomy } from "./words";

function choices(a: Agent, rows: RoutineRow[]) {
  return rows.flatMap((r) =>
    r.workspace_id === a.workspace_id &&
    ["active", "paused", "failing"].includes(r.state) &&
    r.origin === "owner" &&
    !r.hands?.length &&
    !r.check &&
    r.schedule.at == null &&
    "prompt" in r.do &&
    r.do.prompt.trim() &&
    r.do.conversation_id == null &&
    (r.do.agent_id == null ? a.lead : r.do.agent_id === a.id) &&
    r.revision
      ? [{ row: r, prompt: r.do.prompt }]
      : [],
  );
}

function suggest(a: Agent, all: Agent[]) {
  const basic = t("{name} copy", { name: Array.from(a.name).slice(0, 48).join("") });
  const taken = new Set(
    all.filter((item) => item.state !== "archived").map((item) => item.name.toLowerCase()),
  );
  let name = basic;
  for (let n = 2; taken.has(name.toLowerCase()); n++) name = basic + " " + n;
  return name;
}

export async function namedDefaultForCopy(
  call: ReturnType<typeof useCall>,
  agent: Pick<Agent, "state" | "id" | "tools">,
  signal: AbortSignal,
): Promise<BrowserProfileGrant | undefined> {
  if (agent.state === "archived" || !allowsTool(agent, "browser.open")) return;
  const saved = await call("browser.profile_default", { agent: agent.id }, signal);
  if (!saved.available || !saved.choice || ["own", "shared"].includes(saved.choice)) return;
  const profiles = await call("browser.profiles", {}, signal);
  const p = profiles.find((item) => item.id === saved.choice);
  if (p?.kind === "named" && cleanName(p.name) && p.agents?.includes(agent.id) && p.agents.length < 200)
    return { id: p.id, name: p.name };
}

type Review = { agent: Agent; rows: ReturnType<typeof choices>; profile?: BrowserProfileGrant };
export function CopyAgent({
  agent,
  returnTo,
  close,
  stayOnPage = false,
}: {
  agent: Agent;
  returnTo: RefObject<HTMLElement | null>;
  close: () => void;
  stayOnPage?: boolean;
}) {
  const ws = useWorkspace();
  const call = useCall();
  const can = useCan();
  const routines = useHas("routines.list") && can("routines.list") && can("routines.save");
  const owner = useOwner();
  const access = useAgentAccess();
  const schema = useOperations().data?.get("agents.duplicate")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const browser =
    useHasAll([
      "browser.open",
      "browser.profile_default",
      "browser.profiles",
      "browser.profile_agents",
      "browser.profile_default_set",
    ]) &&
    !!schema?.properties?.grant_browser_profile &&
    owner === true &&
    access([agent.id], "manage");
  const { query } = useAgents();
  const [name, rename] = useState(() => suggest(agent, query.data ?? []));
  const [review, set] = useState<Review>();
  const [failure, fail] = useState<ReturnType<typeof asError>>();
  const [selected, choose] = useState<string[]>([]);
  const [grant, allow] = useState<BrowserProfileGrant>();
  const [refresh, reload] = useState(0);
  const copy = useAction("agents.duplicate", { quiet: true });
  const lock = useRef(false);
  // Never replace what the owner is reviewing behind an open dialog. The
  // engine rechecks these exact agent and routine revisions together on save.
  useEffect(() => {
    const stop = new AbortController();
    void Promise.all([
      call("agents.get", { id: agent.id }, stop.signal),
      routines ? call("routines.list", {}, stop.signal) : Promise.resolve([]),
    ]).then(
      async ([a, rows]) => {
        if (stop.signal.aborted) return;
        if (a.id !== agent.id || a.workspace_id !== ws.id) {
          fail(new EngineError({ code: "not_found", message: t("This agent is unavailable.") }));
          return;
        }
        // Browser access is optional. A failed lookup must leave an ordinary copy available.
        const profile = browser
          ? await namedDefaultForCopy(call, a, stop.signal).catch(() => undefined)
          : undefined;
        if (!stop.signal.aborted) set({ agent: a, rows: choices(a, rows), profile });
      },
      (error) => {
        if (!stop.signal.aborted) fail(asError(error));
      },
    );
    return () => stop.abort();
  }, [agent.id, browser, call, routines, refresh, ws.id]);

  const a = review?.agent.id === agent.id && review.agent.workspace_id === ws.id ? review.agent : undefined;
  const expected = a?.copy_revision;
  const profile = browser && a ? review?.profile : undefined;
  const granting = !!profile && profile === grant;
  const rows = routines ? (review?.rows ?? []) : [];
  const unavailable = !!a && (!expected || a.state === "archived");
  const busy = copy.isPending;
  const uncertain = copy.error?.code === "uncertain";
  const disabled = busy || !!copy.error || !name.trim() || !a || unavailable;
  function retry() {
    set(undefined);
    fail(undefined);
    choose([]);
    allow(undefined);
    copy.reset();
    reload((n) => n + 1);
  }
  function save() {
    if (disabled || lock.current || !expected) return;
    lock.current = true;
    const check_ins = Object.fromEntries(
      rows.filter(({ row }) => selected.includes(row.id)).map(({ row }) => [row.id, row.revision]),
    );
    copy.mutate(
      {
        id: agent.id,
        expected,
        name: name.trim(),
        check_ins,
        ...(granting && { grant_browser_profile: profile }),
      },
      {
        onError: () => {
          lock.current = false;
        },
        onSuccess: (result) => {
          close();
          if (result.workspace_id !== ws.id || result.id === agent.id) return;
          const note = selected.length ? t("Copied check-ins are paused. Review them in About.") : undefined;
          if (stayOnPage) toast({ title: t("Agent copy created"), about: note });
          else {
            if (note) toast(note);
            go("/agents/" + result.id + "?tab=may");
          }
        },
      },
    );
  }
  return (
    <Dialog
      open
      width={rows.length ? "lg" : "md"}
      title={t("Make a copy")}
      about={agentName(a ?? agent)}
      returnTo={returnTo}
      onOpenChange={(open) => !open && !busy && close()}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={busy} disabled={disabled} onClick={save}>
            {granting ? t("Create copy and grant access") : t("Create copy")}
          </Button>
        </>
      }
    >
      {failure ? (
        <ErrorNote error={failure} onRetry={retry} />
      ) : !a ? (
        <Waiting />
      ) : unavailable ? (
        <p role="alert">
          {a.state === "archived"
            ? t("Archived agents cannot be copied.")
            : t("Update Chausar on this computer to review copies.")}
        </p>
      ) : (
        <div className="grid min-w-0 gap-4 text-sm">
          <div className={rows.length ? "grid min-w-0 items-start gap-5 md:grid-cols-2" : ""}>
            <div className="grid min-w-0 gap-4">
              <Field label={t("New agent name")}>
                <Input
                  autoFocus
                  value={name}
                  disabled={busy || uncertain}
                  onChange={(e) => rename(e.target.value)}
                />
              </Field>
              <section className="grid min-w-0 gap-2 rounded-lg border border-line p-3">
                <h3 className="flex items-center gap-2 font-medium">
                  <ShieldCheck size={16} />
                  {t(autonomy[a.autonomy ?? "prepare"].title)}
                </h3>
                <p>{t("The copy keeps instructions, AI settings, tools, skills and folder access.")}</p>
                {!!a.extra_dirs?.length && (
                  <ul className="list-inside list-disc [overflow-wrap:anywhere]">
                    {a.extra_dirs.map((d) => (
                      <li key={d}>{d}</li>
                    ))}
                  </ul>
                )}
                {a.network && <p>{t("Commands can use the internet.")}</p>}
                <p className="text-mute">
                  {t("Chats, memories and individual approvals stay with the original.")}
                  {!granting && <> {t("The copy starts with the shared browser.")}</>}
                </p>
                {profile && (
                  <div className="grid min-w-0 gap-1 [overflow-wrap:anywhere]">
                    <Checkbox
                      checked={granting}
                      disabled={busy || !!copy.error}
                      onChange={(on) => allow(on ? profile : undefined)}
                      label={t("Give the copy access to browser profile {profile}", {
                        profile: cleanName(profile.name) + " · " + profile.id.slice(-6),
                      })}
                    />
                    <p className="pl-6 text-xs text-mute">
                      {t(
                        "If you grant access, new tabs use this profile. The copy can use its signed-in accounts where permitted.",
                      )}
                    </p>
                  </div>
                )}
                {a.instructions && (
                  <details>
                    <summary className="cursor-pointer font-medium">{t("Instructions")}</summary>
                    <p className="mt-2 whitespace-pre-wrap [overflow-wrap:anywhere]">{a.instructions}</p>
                  </details>
                )}
              </section>
            </div>
            {rows.length > 0 && (
              <fieldset className="min-w-0">
                <legend className="mb-1 flex items-center gap-2 font-medium">
                  <CalendarClock size={16} />
                  {t("Check-ins")}
                </legend>
                <p className="mb-3 text-mute">
                  {t(
                    "Choose any repeating checks to copy. They stay paused until you turn them on. Chats and one-time reminders stay separate.",
                  )}
                </p>
                <ul className="divide-y divide-line">
                  {rows.map(({ row: r, prompt }) => (
                    <li
                      key={r.id}
                      className="grid min-w-0 gap-1 py-2 [overflow-wrap:anywhere] [&_button]:scroll-mb-24"
                    >
                      <Checkbox
                        label={r.title}
                        disabled={busy || uncertain}
                        checked={selected.includes(r.id)}
                        onChange={(v) =>
                          choose((old) => (v ? [...old, r.id] : old.filter((id) => id !== r.id)))
                        }
                      />
                      <p className="pl-6 text-xs text-mute">
                        {whenOf(r)} · {r.schedule.timezone || ws.timezone}
                      </p>
                      <p className="whitespace-pre-wrap pl-6">{prompt}</p>
                      {"prompt" in r.do && r.do.choice && (
                        <div className="pl-6">
                          <CheckInSummary choice={r.do.choice} />
                        </div>
                      )}
                      <p className="pl-6 text-xs text-mute">
                        {r.quiet && <>{t("Only tell me when there is something to say")} · </>}
                        {t("If Chausar was off at that time")} ·{" "}
                        {r.catch_up === "skip"
                          ? t("Leave it out")
                          : r.catch_up === "each"
                            ? t("Do every one that was missed")
                            : t("Do it once when it is back")}
                      </p>
                    </li>
                  ))}
                </ul>
              </fieldset>
            )}
          </div>
          {copy.error && (
            <ErrorNote
              error={copy.error}
              action={
                uncertain ? (
                  <Button
                    onClick={() => {
                      close();
                      go("/agents");
                    }}
                  >
                    {t("Check the agent list")}
                  </Button>
                ) : (
                  <Button onClick={retry}>{t("Review again")}</Button>
                )
              }
            />
          )}
        </div>
      )}
    </Dialog>
  );
}
