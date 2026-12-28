import { ArrowLeftRight, Download, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Agent, AgentBundle, Output } from "@/contracts";
import { EngineError, useCall, useCurrentServer, useHas, useWorkspace } from "@/engine";
import { useInstanceTransferAccess } from "@/features/settings/instance-transfer-access";
import { settingPath } from "@/features/settings/targets";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, Field, Select } from "@/kit";
import { go } from "@/shell/router";
import {
  rakazoArchive,
  rakazoManifest,
  rakazoProfiles,
  reviewAgentFile,
  type AgentFileReview,
} from "./bot-exchange";
import { BotSetupReview } from "./bot-review";
import { checkText, transferCopy } from "./exchange";
import { agentName } from "./names";
import { checkOpenBotProfile } from "./openbot";
import { AgentDraft } from "./transfer-agent";
import { GroupPicker } from "./transfer-group";
import { importNameConflicts, importNameErrors, suggestImportNames } from "./transfer-names";

export function Transfer({ team, existing }: { team: Agent[]; existing: Agent[] }) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const [open, toggle] = useState(false);
  const canImport = useHas("agents.import");
  const canExport = useHas("agents.export");
  if (!canImport || !canExport) return null;
  return (
    <>
      <Button icon={ArrowLeftRight} onClick={() => toggle(true)} title={t("Import or export agents")}>
        <span className="narrow:sr-only">{t("Import or export agents")}</span>
      </Button>
      {open && (
        <TransferDialog
          key={JSON.stringify([server.id, ws.id])}
          team={team}
          existing={existing}
          close={() => toggle(false)}
        />
      )}
    </>
  );
}

// The team can be rearranged between two reads without any agent changing.
const unordered = (profiles: ReturnType<typeof rakazoProfiles>) =>
  JSON.stringify(profiles.map((profile) => JSON.stringify(profile)).toSorted());

type Preview =
  | (AgentFileReview & { originalNames: string[]; selected?: boolean[] })
  | {
      kind: "download";
      bundle: AgentBundle;
      rakazo?: { ids: string[]; group: boolean; original: ReturnType<typeof rakazoProfiles> };
    };
function TransferDialog({ team, existing, close }: { team: Agent[]; existing: Agent[]; close: () => void }) {
  const call = useCall();
  const ws = useWorkspace();
  const serverTransfer = useInstanceTransferAccess();
  const file = useRef<HTMLInputElement>(null);
  const [id, choose] = useState("");
  const [picking, setPicking] = useState(false);
  const [ticked, tick] = useState<string[]>([]);
  const [review, set] = useState<Preview>();
  const [include, toggle] = useState(false);
  const [result, done] = useState<Output<"agents.import">>();
  const [problem, fail] = useState("");
  const [uncertain, setUncertain] = useState(false);
  const [busy, wait] = useState(false);
  const mounted = useRef(false);
  const pending = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const attempt = async (act: () => Promise<void>) => {
    if (pending.current) return;
    pending.current = true;
    wait(true);
    fail("");
    try {
      await act();
    } catch (error) {
      if (mounted.current) fail(error instanceof Error ? error.message : t("The file could not be read."));
    } finally {
      pending.current = false;
      if (mounted.current) wait(false);
    }
  };
  const open = (f: File) =>
    attempt(async () => {
      const source = await reviewAgentFile(f);
      if (mounted.current)
        set({
          ...source,
          originalNames: source.bundle.agents.map(({ agent }) => agent.name?.trim() ?? ""),
          // Several bots start ticked. Any of them can be left out.
          ...(source.kind === "bots" && { selected: source.bundle.agents.map(() => true) }),
          bundle: suggestImportNames(source.bundle, existing),
        });
    });
  const selected = team.find((a) => a.id === id);
  // An empty list would export everyone, so ids are only ever the ones chosen.
  const exported = async (ids: string[]) => {
    if (!ids.length) throw new Error(t("The team changed. Select the agent again."));
    const bundle = await call("agents.export", { ids });
    if (bundle.agents.length !== ids.length) throw new Error(t("The team changed. Select the agent again."));
    return bundle;
  };
  const preview = (format: "native" | "rakazo" | "group", ids: string[]) =>
    attempt(async () => {
      const bundle = await exported(ids);
      if (!mounted.current) return;
      if (format === "native") {
        checkText(JSON.stringify(bundle));
        set({ bundle, kind: "download" });
        return;
      }
      const original = rakazoProfiles(bundle);
      set({
        kind: "download",
        rakazo: { ids, group: format === "group", original },
        bundle: { format: "chausar.agents/2", agents: original.map((agent) => ({ agent })) },
      });
    });
  const download = review?.kind === "download";
  const rakazo = download ? review.rakazo : undefined;
  const showSettings = review?.kind === "native" || (download && !rakazo);
  const openBot = review?.kind === "openbot" ? review : undefined;
  const draft = review && transferCopy(review.bundle, showSettings && include);
  const picks = review && review.kind !== "download" ? review.selected : undefined;
  const target = picks && draft ? { ...draft, agents: draft.agents.filter((_, i) => picks[i]) } : draft;
  const conflicts =
    review && review.kind !== "download" ? importNameConflicts(review.originalNames, existing) : [];
  const renamed = conflicts.filter((reason, i) => reason && (picks?.[i] ?? true)).length;
  const errors = target && (!download || rakazo) ? importNameErrors(target, download ? [] : existing) : [];
  const names = new Map(target?.agents.map((entry, i) => [entry, errors[i]]));
  const ready =
    !uncertain &&
    !errors.some(Boolean) &&
    !!target?.agents.length &&
    target?.agents.every(
      ({ agent }) => agent.name?.trim() && (review?.kind !== "profile" || agent.instructions?.trim()),
    );
  const finish = () =>
    attempt(async () => {
      if (!target || !ready || result) return;
      for (const { agent } of target.agents) {
        if (openBot) checkOpenBotProfile(agent);
        else {
          checkText(agent.name ?? "");
          if (agent.instructions?.trim()) checkText(agent.instructions);
        }
      }
      const zip = rakazo?.group ? rakazoArchive(target) : undefined;
      const text = zip ? "" : JSON.stringify(rakazo ? rakazoManifest(target) : target, null, 2);
      if (!zip) checkText(text);
      if (download) {
        if (rakazo) {
          // Recheck access and the source, without replacing the reviewed edits.
          const current = await exported(rakazo.ids);
          if (!mounted.current) return;
          if (unordered(rakazoProfiles(current)) !== unordered(rakazo.original))
            throw new Error(t("The agent changed. Go back and review the setup again."));
        }
        const href = URL.createObjectURL(
          zip ? new Blob([zip], { type: "application/zip" }) : new Blob([text], { type: "application/json" }),
        );
        const name = (target.agents[0]?.agent.name ?? "")
          .replace(/[^\p{L}\p{N} -]+/gu, "")
          .trim()
          .slice(0, 60);
        Object.assign(document.createElement("a"), {
          href,
          download: zip
            ? "bot-exports.zip"
            : rakazo
              ? "bot-export.json"
              : (name || "Chausar") + ".agent.json",
        }).click();
        window.setTimeout(() => URL.revokeObjectURL(href), 10000);
        close();
      } else {
        try {
          const imported = await call("agents.import", { bundle: target });
          if (mounted.current) done(imported);
        } catch (error) {
          if (!(error instanceof EngineError) || error.code !== "uncertain") throw error;
          if (mounted.current) {
            setUncertain(true);
            fail(
              t(
                "The connection dropped before import was confirmed. Check the workspace for the agents before trying again.",
              ),
            );
          }
        }
      }
    });
  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o && !pending.current) close();
      }}
      title={
        result
          ? t("Agents added")
          : review
            ? download
              ? rakazo
                ? t("Review Rakazo setup")
                : t("Review download")
              : t("Review import")
            : t("Import or export agents")
      }
      actions={
        result || uncertain ? (
          <Button onClick={close}>{t("Done")}</Button>
        ) : review ? (
          <>
            <Button
              disabled={busy}
              kind="ghost"
              onClick={() => {
                set(undefined);
                toggle(false);
                fail("");
              }}
            >
              {t("Back")}
            </Button>
            <Button kind="primary" busy={busy} disabled={!ready} onClick={finish}>
              {download
                ? rakazo
                  ? t("Download Rakazo setup")
                  : t("Download agent")
                : picks && !target?.agents.length
                  ? t("Select agents to add")
                  : tn(target?.agents.length ?? 0, "Add one agent", "Add {n} agents")}
            </Button>
          </>
        ) : undefined
      }
    >
      <div className="flex min-w-0 flex-col gap-4">
        <p className="text-sm text-mute">{t("Workspace · {name}", { name: ws.name })}</p>
        {problem && (
          <p role="alert" className="text-sm text-fail">
            {problem}
          </p>
        )}
        {result ? (
          <>
            <p>{t("No task has started. Open an agent to check its settings.")}</p>
            {result.notes.length > 0 && (
              <ul className="list-disc pl-5 text-sm text-fg2">
                {result.notes.map((note, i) => (
                  <li className="wrap-anywhere" key={i}>
                    {said(note)}
                  </li>
                ))}
              </ul>
            )}
            {result.agents.map((a) => (
              <Button
                key={a.id}
                onClick={() => {
                  close();
                  go("/agents/" + a.id);
                }}
              >
                {agentName(a)}
              </Button>
            ))}
          </>
        ) : !review ? (
          <>
            <section className="flex flex-col items-start gap-2 rounded-xl border border-line p-4">
              <h3 className="font-semibold">{t("Bring an agent here")}</h3>
              <p className="text-sm text-mute">
                {t(
                  "Choose a Chausar agent file, an OpenBot ZIP, a Rakazo or Grok Bot setup (JSON or ZIP), or a text profile such as SOUL.md or AGENTS.md.",
                )}
              </p>
              <input
                ref={file}
                aria-label={t("Agent file")}
                className="hidden"
                type="file"
                accept=".json,.zip,.md,.txt"
                onChange={(e) => {
                  const f = e.target.files?.[0];
                  e.target.value = "";
                  if (f) void open(f);
                }}
              />
              <Button icon={Upload} disabled={busy} onClick={() => file.current?.click()}>
                {t("Choose agent file")}
              </Button>
              {serverTransfer && (
                <Button
                  kind="ghost"
                  disabled={busy}
                  onClick={() => {
                    close();
                    go(settingPath("instance-transfer"));
                  }}
                >
                  {t("Transfer agents between servers")}
                </Button>
              )}
            </section>
            {team.length > 0 && (
              <section className="flex flex-col items-start gap-3 rounded-xl border border-line p-4">
                <h3 className="font-semibold">{t("Take an agent with you")}</h3>
                <div className="w-full">
                  <Field label={t("Agent to export")}>
                    <Select
                      disabled={busy}
                      value={id}
                      onChange={choose}
                      placeholder={t("Choose an agent")}
                      options={team.map((a) => ({ value: a.id, label: agentName(a) }))}
                    />
                  </Field>
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    icon={Download}
                    busy={busy}
                    disabled={!selected}
                    onClick={() => selected && preview("native", [selected.id])}
                  >
                    {t("Review download")}
                  </Button>
                  <Button
                    icon={Download}
                    busy={busy}
                    disabled={!selected}
                    onClick={() => selected && preview("rakazo", [selected.id])}
                  >
                    {t("Review Rakazo setup")}
                  </Button>
                </div>
                {team.length > 1 && !picking && (
                  <Button kind="ghost" disabled={busy} onClick={() => setPicking(true)}>
                    {t("Choose several agents")}
                  </Button>
                )}
                {team.length > 1 && picking && (
                  <GroupPicker
                    team={team}
                    ticked={ticked}
                    change={tick}
                    busy={busy}
                    review={(ids) => preview("group", ids)}
                  />
                )}
              </section>
            )}
          </>
        ) : (
          <>
            <p className="text-sm">
              {download
                ? t(
                    "Conversations, memory and sign-ins stay here. Check the text for sensitive details before sharing.",
                  )
                : t(
                    "New agents get their own names. Review the instructions carefully. They can influence future work.",
                  )}
            </p>
            {showSettings && (
              <Checkbox
                label={t("Include model, tool and skill settings")}
                checked={include}
                onChange={toggle}
              />
            )}
            <div className="rounded-lg bg-inner p-3 text-sm text-fg2">
              {rakazo
                ? rakazo.group
                  ? t(
                      "Only the names, descriptions and instructions below go into this ZIP, one file for each agent. Remove personal details before downloading. Groups, accounts, permissions, skills, routines and files stay here.",
                    )
                  : t(
                      "Only the name, description and instructions below go into this JSON file. Remove personal details before downloading. Accounts, permissions, skills, routines and files stay here.",
                    )
                : include
                  ? t(
                      "Empty tool or skill lists use workspace defaults. Imported skills wait for review. Import removes browser access, network access and extra folders.",
                    )
                  : t(
                      "Profile only. The new agent uses the workspace AI and core tools, starts by suggesting changes and has no assigned skills. No folders or browser profiles come with it.",
                    )}
            </div>
            {review.kind === "bots" && draft && <BotSetupReview setup={review.setup} bundle={draft} />}
            {renamed > 0 && (
              <p role="status" className="text-sm">
                {tn(
                  renamed,
                  "One name is already used or repeated. Check the new name before adding.",
                  "{n} names are already used or repeated. Check the new names before adding.",
                )}
              </p>
            )}
            {openBot && (
              <p className="text-sm">
                {t(
                  "OpenBot descriptions appear below as editable instructions. Only names, roles and the instructions you keep will be added. Files, skills, routines, memory, chats and sign-ins stay behind.",
                )}
              </p>
            )}
            {draft?.agents.map((entry, i) => (
              <AgentDraft
                key={i}
                entry={entry}
                original={review.kind === "download" ? undefined : review.originalNames[i]}
                conflict={conflicts[i]}
                error={names.get(entry)}
                busy={busy || uncertain}
                included={picks?.[i] ?? true}
                include={
                  review.kind !== "download" && picks && picks.length > 1
                    ? (on) => set({ ...review, selected: picks.with(i, on) })
                    : undefined
                }
                editRole={Boolean(openBot)}
                editDescription={Boolean(rakazo)}
                settings={include}
                apps={review.kind === "bots" ? (review.setup.apps[i] ?? []) : undefined}
                patch={(fields) =>
                  set({
                    ...review,
                    bundle: {
                      ...review.bundle,
                      agents: review.bundle.agents.map((a, n) =>
                        i === n ? { ...a, agent: { ...a.agent, ...fields } } : a,
                      ),
                    },
                  })
                }
              />
            ))}
            {include && (
              <details>
                <summary className="cursor-pointer text-sm">
                  {t("Review every setting and skill file")}
                </summary>
                <pre className="mt-2 max-h-72 overflow-auto bg-inner p-3 text-xs whitespace-pre-wrap wrap-anywhere">
                  {JSON.stringify(target, null, 2)}
                </pre>
              </details>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
