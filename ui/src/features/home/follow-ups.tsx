import { useQueries, useQuery } from "@tanstack/react-query";
import { MessagesSquare, RefreshCw } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useCurrentServer, useEngine, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { currentServer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Segmented, full, prefs, toast, useStore } from "@/kit";
import { decide, mayAlert, readServer, serversFor } from "./follow-up-data";
import { TeammateFollowUps } from "./teammate-follow-ups";
import {
  type Options,
  type Row,
  type Topic,
  choices,
  defaults,
  lists,
  reader,
  withinHours,
} from "./follow-up-model";

const labels = () => ({
  pinned: t("Pinned chats"),
  unread: t("Unread chats"),
  reply: t("Unanswered mail"),
  meeting: t("Meetings"),
});

function usePerson() {
  const server = useCurrentServer();
  const me = useOp("people.me", {}, { topics: ["devices"] });
  const online = useStatus().state === "online";
  const workspace = useWorkspace();
  const who = me.isSuccess && (me.data.device_id || me.data.role === "owner") ? reader(me.data) : "";
  const id = JSON.stringify([server.url, who]);
  const options = useStore(choices, (v) => v[id] ?? defaults);
  if (
    !online ||
    !who ||
    workspace.state !== "active" ||
    (me.data?.workspaces && !me.data.workspaces.includes(workspace.id))
  )
    return null;
  return { id, who, options, role: me.data?.role };
}

type Person = NonNullable<ReturnType<typeof usePerson>>;
const live = {
  gcTime: 0,
  retry: false,
  refetchOnMount: "always",
  refetchOnWindowFocus: "always",
  refetchInterval: 30000,
} as const;

function useList({ id, who, options }: Person, controls = false, enabled = true) {
  const engine = useEngine();
  const server = useCurrentServer();
  const relay = useHasAll(["servers.call", "servers.list"]) && who === "owner";
  const directory = useQuery({
    ...live,
    enabled,
    queryKey: ["follow-up-servers", id, relay],
    queryFn: ({ signal }) =>
      serversFor(engine, relay, server.name === "This computer" ? t("This computer") : server.name, signal),
    meta: { topics: ["devices", "servers"] },
  });
  const all = directory.isSuccess && directory.isFetchedAfterMount ? directory.data : [];
  const includes = (s: (typeof all)[number]) =>
    s.remote ? options.remotes.includes(s.id) : !options.excluded.includes(s.id);
  const selected = enabled ? all.filter((s) => includes(s) && s.available) : [];
  const queries = useQueries({
    queries: selected.map((s) => ({
      ...live,
      queryKey: ["follow-up-list", id, s, controls ? null : options.excluded],
      queryFn: ({ signal }: { signal: AbortSignal }) =>
        readServer(
          engine,
          s,
          who,
          controls ? undefined : options,
          AbortSignal.any([signal, AbortSignal.timeout(12000)]),
        ),
      meta: {
        topics: [
          "devices",
          "workspaces",
          "connections",
          "inbox",
          "inbox_threads",
          "calendar",
          "cal_events",
          "agents",
          "conversations",
          "messages",
          "settings",
        ],
      },
    })),
  });
  const spaces = queries.flatMap((q) => (q.isSuccess && q.isFetchedAfterMount ? q.data : []));
  const missing = all.filter((s) => includes(s) && (!s.available || queries[selected.indexOf(s)]?.isError));
  const busy = directory.isFetching || queries.some((q) => q.isFetching);
  function refresh() {
    void directory.refetch();
    for (const q of queries) void q.refetch();
  }
  return {
    engine,
    all,
    spaces,
    ...lists(spaces, Math.max(0, ...queries.map((q) => q.dataUpdatedAt))),
    includes,
    missing,
    busy,
    refresh,
    error: directory.isError,
  };
}

type View = ReturnType<typeof useList>;
type Tab = "today" | "history" | "teammates" | "sources";

export function FollowUps() {
  const person = usePerson();
  const [open, show] = useState<string>();
  if (!person) return null;
  return (
    <>
      <Button icon={MessagesSquare} aria-haspopup="dialog" onClick={() => show(person.id)}>
        {t("My follow-ups")}
      </Button>
      {open === person.id && <Panel key={person.id} person={person} close={() => show(undefined)} />}
    </>
  );
}

function Panel({ person, close }: { person: Person; close: () => void }) {
  const [tab, select] = useState<Tab>("today");
  const workspace = useWorkspace();
  const hasTeammates = useHasAll([
    "tasks.chat_follow_ups",
    "tasks.track_chat_follow_up",
    "tasks.dismiss_chat_follow_up",
  ]);
  const teammates = hasTeammates && (person.role === "owner" || person.role === "member");
  const showTeammates = teammates && tab === "teammates";
  const view = useList(person, tab === "sources", !showTeammates);
  const [message, say] = useState("");
  const [saving, wait] = useState(false);
  const pending = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => pending.current?.abort(), [person.options]);
  const rows = tab === "today" ? view.today : view.history;
  async function change(row: Row, snooze: boolean) {
    if (pending.current) return;
    const ctl = new AbortController();
    pending.current = ctl;
    wait(true);
    say("");
    try {
      await decide(
        view.engine,
        person.who,
        row,
        snooze,
        AbortSignal.any([ctl.signal, AbortSignal.timeout(15000)]),
        () => {
          const server = currentServer(servers.get());
          return (
            server?.url === view.engine.link.url &&
            server.token === view.engine.link.token &&
            (choices.get()[person.id] ?? defaults) === person.options
          );
        },
      );
      say(snooze ? t("Snoozed until tomorrow") : t("Follow-up closed"));
    } catch {
      say(t("Could not confirm this follow-up. Refresh and check its source."));
    } finally {
      pending.current = null;
      wait(false);
      if (!ctl.signal.aborted) view.refresh();
    }
  }

  return (
    <Dialog
      open
      onOpenChange={close}
      title={t("My follow-ups")}
      width="md"
      about={t("Only your list changes. Chats, mail and calendar events stay as they are.")}
      actions={
        !showTeammates && (
          <Button icon={RefreshCw} busy={view.busy} disabled={saving} onClick={view.refresh}>
            {t("Refresh list")}
          </Button>
        )
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <Segmented<Tab>
          label={t("My follow-ups")}
          value={tab}
          onChange={(v) => {
            select(v);
            say("");
          }}
          options={[
            { value: "today", label: t("Today") },
            { value: "history", label: t("History") },
            ...(teammates ? [{ value: "teammates" as const, label: t("Teammate work") }] : []),
            { value: "sources", label: t("Sources and alerts") },
          ]}
        />
        {!showTeammates && view.error && (
          <p role="alert">{t("Could not check your servers. Refresh the list.")}</p>
        )}
        {!showTeammates &&
          view.missing.map((s) => (
            <p key={s.id} role="status" className="text-sm text-fg2">
              {t("Unavailable · {name}", { name: s.name })}
            </p>
          ))}
        {message && (
          <p role="status" className="text-sm">
            {message}
          </p>
        )}
        {showTeammates ? (
          <TeammateFollowUps key={workspace.id} close={close} />
        ) : tab === "sources" ? (
          <Controls person={person} view={view} disabled={saving} />
        ) : (
          <>
            <p className="text-sm text-fg2">
              {tab === "today"
                ? t("Up to three follow-ups, pinned chats first. Dates use each workspace’s time zone.")
                : t("Recent decisions appear while their sources are available and selected.")}
            </p>
            {rows.length ? (
              <ul className="divide-y divide-line">
                {rows.map(({ space, item, decision }, i) => (
                  <li
                    key={JSON.stringify([space.server.id, space.key, item.ref, decision?.id, i])}
                    className="space-y-1 py-3"
                  >
                    <p className="text-sm text-fg2">
                      <bdi>{space.server.name}</bdi> · <bdi>{space.name}</bdi>
                    </p>
                    <h3 className="font-semibold">
                      <bdi>{item.title}</bdi>
                    </h3>
                    <p className="text-sm text-fg2">
                      {labels()[item.topic]} · {full(item.at, { timeZone: space.zone })} · {space.zone}
                    </p>
                    {tab === "today"
                      ? space.review && (
                          <div className="flex flex-wrap gap-2 pt-1">
                            <Button size="sm" disabled={saving} onClick={() => change({ space, item }, true)}>
                              {t("Snooze until tomorrow")}
                            </Button>
                            <Button
                              size="sm"
                              disabled={saving}
                              onClick={() => change({ space, item }, false)}
                            >
                              {t("Close follow-up")}
                            </Button>
                          </div>
                        )
                      : decision && (
                          <p className="text-sm">
                            {decision.until
                              ? t("Snoozed until {date}", {
                                  date: new Date(decision.until).toISOString().slice(0, 10),
                                })
                              : t("Follow-up closed")}{" "}
                            · {full(decision.at, { timeZone: space.zone })}
                          </p>
                        )}
                  </li>
                ))}
              </ul>
            ) : (
              !view.error && (
                <p role="status" className="py-4 text-fg2">
                  {view.busy
                    ? t("Checking sources")
                    : tab === "today"
                      ? t("No follow-ups for today.")
                      : t("No recent decisions.")}
                </p>
              )
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

function Controls({ person, view, disabled }: { person: Person; view: View; disabled: boolean }) {
  const { id, options } = person;
  const save = (patch: Partial<Options>) => choices.set((v) => ({ ...v, [id]: { ...options, ...patch } }));
  function toggle(key: string, remote = false) {
    const field = remote ? "remotes" : "excluded";
    const ids = options[field];
    save({ [field]: ids.includes(key) ? ids.filter((k) => k !== key) : [...ids, key] });
  }
  const check = (key: string, label: string) => (
    <Checkbox
      key={key}
      checked={!options.excluded.includes(key)}
      onChange={() => toggle(key)}
      label={label}
      disabled={disabled}
    />
  );
  const topics = labels();
  return (
    <div className="space-y-5 text-sm">
      <p className="text-fg2">
        {t("Saved for you on this device. Other notifications keep their own settings.")}
      </p>
      <fieldset className="grid gap-3">
        <legend className="mb-2 font-medium">{t("Servers")}</legend>
        {view.all.map((s) => (
          <Checkbox
            key={s.id}
            label={s.name}
            checked={view.includes(s)}
            disabled={disabled}
            onChange={() => toggle(s.id, !!s.remote)}
          />
        ))}
      </fieldset>
      <fieldset className="flex flex-wrap gap-4">
        <legend className="mb-2 font-medium">{t("Topics")}</legend>
        {(Object.keys(topics) as Topic[]).map((key) => check(key, topics[key]))}
      </fieldset>
      <fieldset className="grid gap-2">
        <legend className="mb-2 font-medium">{t("Agents, chats, mailboxes and calendars")}</legend>
        {view.spaces.map((s) => (
          <details key={s.server.id + s.key}>
            <summary className="cursor-pointer py-1 text-fg2">
              {s.server.name} · {s.name}
            </summary>
            <div className="grid gap-3 py-2 pl-4">
              {s.contributors.length
                ? s.contributors.map((c) => check(c.id, c.label))
                : t("No sources for these topics.")}
            </div>
          </details>
        ))}
      </fieldset>
      <fieldset className="space-y-3">
        <Checkbox
          label={t("Alert me in Chausar")}
          checked={options.alerts}
          disabled={disabled}
          onChange={(alerts) => save({ alerts })}
        />
        {options.alerts && (
          <>
            <div className="flex flex-wrap gap-3">
              <Field label={t("Alerts from")}>
                <Input
                  type="time"
                  value={options.from}
                  disabled={disabled}
                  onChange={(e) => save({ from: e.target.value })}
                />
              </Field>
              <Field label={t("Alerts until")}>
                <Input
                  type="time"
                  value={options.to}
                  disabled={disabled}
                  onChange={(e) => save({ to: e.target.value })}
                />
              </Field>
            </div>
            <p className="text-fg2">
              {t("Device time. Matching times pause alerts. Workspace quiet hours still apply.")}
            </p>
          </>
        )}
      </fieldset>
    </div>
  );
}

// One content-free notice for new suggestions while the app is in front.
// No background polling of other servers unless this reader opts in.
export function FollowUpAlerts() {
  const person = usePerson();
  return person?.options.alerts ? <Alerts key={person.id} person={person} /> : null;
}
function Alerts({ person }: { person: Person }) {
  const view = useList(person);
  const told = useRef(new Set<string>());
  useEffect(() => {
    const allowed = () =>
      document.hasFocus() &&
      !(prefs.get().noticesMutedUntil > Date.now()) &&
      withinHours(person.options, new Date()) &&
      choices.get()[person.id] === person.options;
    if (view.busy || !allowed()) return;
    const ctl = new AbortController();
    async function alert() {
      for (const { space, item, decision } of view.today) {
        const key = JSON.stringify([space.server.id, space.key, item.ref, decision?.at]);
        if (item.muted || told.current.has(key)) continue;
        const ok = await mayAlert(view.engine, space, item, ctl.signal).catch(() => false);
        if (ctl.signal.aborted || !allowed()) return;
        if (!ok) continue;
        told.current.add(key);
        toast({ title: t("You have follow-ups on Home."), about_key: "personal-follow-ups" });
      }
    }
    void alert();
    return () => ctl.abort();
  }, [view, person]);
  return null;
}
