import { MoveNotice } from "./transfer-team";
import { ChatDeliverySetting } from "./chat-delivery";
import { ReconnectServer } from "./server-reconnect";
import { ServerStorage } from "./server-storage";
import { workspaceName } from "@/engine/workspace-name";
import { Ellipsis, Plus, RefreshCw } from "lucide-react";
import { useState } from "react";
import type { Server, WakeList, Worker } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { Experiments } from "./experiments";
import { ServerSummarySettings } from "@/features/ai/chat-summary-settings";
import { ScriptChoice } from "@/features/agents/script-choice";
import { OpeningPlans } from "@/features/agents/opening-plans";
import { AgentStartedChats } from "@/features/agents/agent-started-chats";
import { CommitAttribution } from "@/features/agents/commit-attribution";
import { ServerGuidance } from "@/features/agents/server-guidance";
import { SettingTarget } from "./target";
import { AgentLimit } from "./agent-limit";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Checkbox,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  Load,
  Menu,
  Section,
  Select,
  StateLabel,
  type StateWords,
  Time,
  confirm,
  toast,
} from "@/kit";

const serverWords: StateWords = {
  answering: ["done", "Answering"],
  not_answering: ["trouble", "Not answering"],
  other_version: ["needs", "Another version"],
  refused: ["trouble", "No longer accepts this computer"],
};
const workerWords: StateWords = {
  giving: ["working", "Moving there"],
  working: ["done", "Works there"],
  releasing: ["working", "Being taken back"],
  fetching: ["working", "Coming back"],
  checked: ["working", "Checked here"],
  waking_here: ["working", "Being switched on here"],
  back: ["done", "Back here"],
  not_given: ["quiet", "Stayed here"],
};

/**
 * Other engines of the owner's: a server that keeps work going while this computer is off. Each says
 * whether it answers, its version, when it was last seen, what is wrong and the one thing to do. A
 * workspace's work can be given to one and taken back.
 */
export function Servers() {
  const servers = useOp("servers.list", {});
  const workers = useOp("servers.workers", {});
  const [adding, setAdding] = useState(false);
  return (
    <>
      <Section
        title={t("Servers")}
        aside={
          <Button icon={Plus} onClick={() => setAdding(true)}>
            {t("Add a server")}
          </Button>
        }
      >
        <p className="mb-3 text-fg2">
          {t(
            "A server of your own keeps work going while this computer is off. Set one up with chausar deploy, then add it here with the code it printed.",
          )}
        </p>
        <Load
          query={servers}
          empty={<p className="py-2 text-fg2">{t("No server yet.")}</p>}
          isEmpty={(l) => l.length === 0}
        >
          {(list) => (
            <ul className="flex flex-col gap-4">
              {list.map((s) => (
                <ServerCard
                  key={s.id}
                  s={s}
                  refresh={() => void servers.refetch()}
                  workers={(workers.data ?? []).filter((w) => w.server_id === s.id)}
                />
              ))}
            </ul>
          )}
        </Load>
      </Section>
      <ServerStorage />
      <AgentLimit />
      <SettingTarget name="server-guidance">
        <ServerGuidance />
      </SettingTarget>
      <CommitAttribution />
      <SettingTarget name="chat-delivery">
        <ChatDeliverySetting />
      </SettingTarget>
      <SettingTarget name="script-access">
        <ScriptChoice />
      </SettingTarget>
      <AgentStartedChats />
      <OpeningPlans />
      <ServerSummarySettings />
      <Experiments />
      {adding && (
        <AddServer
          onClose={() => {
            setAdding(false);
            void servers.refetch();
          }}
        />
      )}
    </>
  );
}

function ServerCard({ s, workers, refresh }: { s: Server; workers: Worker[]; refresh: () => void }) {
  const check = useAction("servers.health", {
    quiet: true,
    onSuccess: () => toast(t("{name} answers", { name: s.name })),
  });
  const remove = useAction("servers.remove", {
    onSuccess: () => toast(t("{name} was removed", { name: s.name })),
  });
  const [giving, setGiving] = useState(false);
  const [taking, setTaking] = useState<Worker | null>(null);
  const answering = s.state === "answering" || s.state === "other_version";
  const there = useOp("servers.work", { id: s.id }, { enabled: answering });
  const role = (there.data as { role?: string } | undefined)?.role;
  const canMove = answering && there.isSuccess && !there.isFetching && role === "owner";
  const busy = workers.filter((w) => !["working", "back", "not_given"].includes(w.state));
  const ask = async () => {
    const yes = await confirm({
      title: t("Remove {name}?", { name: s.name }),
      about: t("This computer forgets it and its key. Chausar on it keeps running."),
      action: t("Remove"),
      danger: true,
    });
    if (yes) remove.mutate({ id: s.id }, { onSettled: refresh });
  };
  return (
    <li className="rounded-lg border border-line p-4">
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div className="min-w-0">
          <h3 className="font-semibold">{s.name}</h3>
          <p className="break-all font-mono text-sm text-fg2">{s.url}</p>
        </div>
        <div className="flex items-center gap-2">
          <StateLabel state={s.state} words={serverWords} />
          <Menu
            label={t("Change {name}", { name: s.name })}
            trigger={<IconButton icon={Ellipsis} label={t("Change {name}", { name: s.name })} />}
            items={[{ label: t("Remove"), danger: true, onSelect: () => void ask() }]}
          />
        </div>
      </div>
      <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
        <dt className="text-fg2">{t("Version")}</dt>
        <dd>{s.version ?? t("Not known yet")}</dd>
        <dt className="text-fg2">{t("Last seen")}</dt>
        <dd>{s.last_ok_at ? <Time at={s.last_ok_at} /> : t("Never")}</dd>
      </dl>
      {s.problem && (
        <div className="mt-3 rounded-md bg-fail-soft px-3 py-2" role="status">
          <p className="font-medium">{said(s.problem)}</p>
          {s.next_step && <p className="text-fg2">{said(s.next_step)}</p>}
        </div>
      )}
      <div className="mt-3 flex flex-wrap gap-2">
        <Button
          icon={RefreshCw}
          busy={check.isPending}
          onClick={() =>
            check.mutate({ id: s.id }, { onSettled: refresh, onSuccess: () => void there.refetch() })
          }
        >
          {t("Check now")}
        </Button>
        {s.state === "refused" && (
          <ReconnectServer
            server={s}
            refresh={() => {
              check.reset();
              refresh();
            }}
          />
        )}
        {canMove && <Button onClick={() => setGiving(true)}>{t("Give work to it")}</Button>}
      </div>
      {check.error && <ErrorNote className="mt-3" error={check.error} />}
      {busy.map((w) => (
        <p key={w.id} className="mt-3 flex flex-wrap items-center gap-2 text-sm">
          <span className="font-medium">{w.workspace_name}</span>
          <StateLabel state={w.state} words={workerWords} />
          {w.problem && <span className="text-fg2">{said(w.problem)}</span>}
        </p>
      ))}
      {answering && (
        <div className="mt-4">
          {role === "member" || role === "viewer" ? (
            <p className="mb-1 text-sm text-fg2">
              {t("Connected as {role}. Only an owner on this server can move workspaces.", {
                role: role === "member" ? t("Member") : t("Viewer"),
              })}
            </p>
          ) : (
            <h4 className="mb-1 font-medium">{t("What runs there")}</h4>
          )}
          <Load query={there} rows={2}>
            {(n) =>
              n.workspaces.length === 0 ? (
                <p className="text-fg2">{t("No workspace there yet.")}</p>
              ) : (
                <ul className="divide-y divide-line border-y border-line">
                  {n.workspaces.map((w) => {
                    const mine = workers.find((x) => x.workspace_id === w.id && x.state === "working");
                    return (
                      <li key={w.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 py-2.5">
                        <div className="min-w-0 flex-1 basis-56">
                          <p>
                            {w.name}
                            {w.from_here && <span className="text-fg2"> · {t("given from here")}</span>}
                          </p>
                          {role === "owner" && (
                            <p className="text-sm text-fg2">
                              {[
                                tn(w.agents, "1 agent", "{n} agents"),
                                tn(w.workflows, "1 workflow", "{n} workflows"),
                                w.running.length
                                  ? tn(w.running.length, "1 at work now", "{n} at work now")
                                  : t("nothing at work now"),
                              ].join(" · ")}
                            </p>
                          )}
                          {w.running.length > 0 && (
                            <p className="truncate text-sm text-fg2">{w.running.join(", ")}</p>
                          )}
                        </div>
                        {mine && canMove && (
                          <Button onClick={() => setTaking(mine)}>{t("Take it back")}</Button>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )
            }
          </Load>
        </div>
      )}
      {giving && role === "owner" && <Give server={s} onClose={() => setGiving(false)} />}
      {taking && role === "owner" && <TakeBack worker={taking} server={s} onClose={() => setTaking(null)} />}
    </li>
  );
}

function AddServer({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [code, setCode] = useState("");
  const add = useAction("servers.add", {
    quiet: true,
    onSuccess: (s) => {
      toast(t("{name} is added", { name: s.name }));
      onClose();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !add.isPending && onClose()}
      title={t("Add a server")}
      width="sm"
      actions={
        <Button
          kind="primary"
          type="submit"
          form="add-server"
          busy={add.isPending}
          disabled={!code.trim() || !url.trim()}
        >
          {t("Add")}
        </Button>
      }
    >
      <form
        id="add-server"
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (add.isPending || !url.trim() || !code.trim()) return;
          add.mutate({ name: name.trim() || url.trim(), url: url.trim(), code: code.trim() });
          setCode("");
        }}
      >
        <Field label={t("Name")}>
          <Input autoFocus value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field
          label={t("Address")}
          hint={t("Such as http://127.0.0.1:4690 through an ssh tunnel, or your own https address.")}
        >
          <Input value={url} required inputMode="url" onChange={(e) => setUrl(e.target.value)} />
        </Field>
        <Field
          label={t("Pairing code")}
          hint={t("The code chausar deploy printed, or a new one from chausar pair on the server.")}
        >
          <Input
            type="password"
            value={code}
            required
            autoComplete="off"
            onChange={(e) => setCode(e.target.value)}
          />
        </Field>
        {add.error && <ErrorNote error={add.error} />}
      </form>
    </Dialog>
  );
}

/** What would start, and whether to keep it all as it was. */
function WhatStarts({ list, all, setAll }: { list: WakeList; all: boolean; setAll: (v: boolean) => void }) {
  if (list.items.length === 0) return <p className="mb-3">{t("Nothing in it would start by itself.")}</p>;
  return (
    <>
      <p className="mb-2 font-medium">
        {tn(list.items.length, "1 thing would start", "{n} things would start")}
      </p>
      <ul className="mb-3 max-h-64 divide-y divide-line overflow-y-auto border-y border-line">
        {list.items.map((i) => (
          <li key={i.id} className="py-2">
            <p>{i.title}</p>
            <p className="text-sm text-fg2">{i.detail}</p>
          </li>
        ))}
      </ul>
      <Checkbox label={t("Keep everything as it was")} checked={all} onChange={setAll} />
      {!all && (
        <p className="mt-1 text-sm text-fg2">
          {t(
            "Otherwise rules that allow without asking are off, agents ask first and earlier yeses no longer count.",
          )}
        </p>
      )}
    </>
  );
}

function Give({ server, onClose }: { server: Server; onClose: () => void }) {
  const all = useOp("workspaces.list", {}).data?.filter((w) => w.state === "active") ?? [];
  const [ws, setWs] = useState<string>("");
  const [keepAll, setKeepAll] = useState(false);
  const chosen = ws || all[0]?.id || "";
  const list = useOp("transfer.waking", { workspace_id: chosen }, { enabled: Boolean(chosen) });
  const give = useAction("servers.give", {
    quiet: true,
    onSuccess: (w) => {
      toast(t("{name} works on {server} now", { name: w.workspace_name, server: server.name }));
      onClose();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !give.isPending && onClose()}
      title={t("Give work to {server}", { server: server.name })}
      actions={
        <Button
          kind="primary"
          busy={give.isPending}
          disabled={!list.data}
          onClick={() =>
            list.data &&
            give.mutate({
              server_id: server.id,
              workspace_id: chosen,
              seen: list.data.content,
              keep: keepAll ? { all: true, ids: [] } : { all: false, ids: [] },
            })
          }
        >
          {t("Give it")}
        </Button>
      }
    >
      <p className="mb-3 text-fg2">
        {t(
          "Its agents, workflows and routines then work there, also while this computer is off. Here it is put away until you take it back. It is never awake in both places.",
        )}
      </p>
      <MoveNotice />
      <Field label={t("Workspace")} className="mb-4">
        <Select
          value={chosen}
          onChange={setWs}
          options={all.map((w) => ({ value: w.id, label: workspaceName(w, all) }))}
        />
      </Field>
      <Load query={list} rows={3}>
        {(l) => <WhatStarts list={l} all={keepAll} setAll={setKeepAll} />}
      </Load>
      {give.error && <ErrorNote className="mt-3" error={give.error} />}
    </Dialog>
  );
}

function TakeBack({ worker, server, onClose }: { worker: Worker; server: Server; onClose: () => void }) {
  const list = useOp("servers.take_back_list", { worker_id: worker.id });
  const [keepAll, setKeepAll] = useState(false);
  const take = useAction("servers.take_back", {
    quiet: true,
    onSuccess: () => {
      toast(t("{name} works here again", { name: worker.workspace_name }));
      onClose();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !take.isPending && onClose()}
      title={t("Take {name} back from {server}", { name: worker.workspace_name, server: server.name })}
      actions={
        <Button
          kind="primary"
          busy={take.isPending}
          disabled={!list.data}
          onClick={() =>
            list.data &&
            take.mutate({
              worker_id: worker.id,
              seen: list.data.content,
              keep: keepAll ? { all: true, ids: [] } : { all: false, ids: [] },
            })
          }
        >
          {t("Take it back")}
        </Button>
      }
    >
      <p className="mb-3 text-fg2">
        {t(
          "It is put asleep there, comes here, is checked and switched on here, and only then put away there. Work running there ends first.",
        )}
      </p>
      <Load query={list} rows={3}>
        {(l) => <WhatStarts list={l} all={keepAll} setAll={setKeepAll} />}
      </Load>
      {take.error && <ErrorNote className="mt-3" error={take.error} />}
    </Dialog>
  );
}
