import { ArrowLeftRight, Download, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Agent, AgentBundle, Output } from "@/contracts";
import { useCall, useCurrentServer, useHas, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, Field, Input, Select, Textarea } from "@/kit";
import { go } from "@/shell/router";
import { agentName } from "./names";
import { checkText, maxSize, readAgentFile, transferCopy } from "./exchange";

export function Transfer({ team }: { team: Agent[] }) {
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
        <TransferDialog key={JSON.stringify([server.id, ws.id])} team={team} close={() => toggle(false)} />
      )}
    </>
  );
}

type Preview = { bundle: AgentBundle; mode: "import" | "profile" | "download" };
function TransferDialog({ team, close }: { team: Agent[]; close: () => void }) {
  const call = useCall();
  const ws = useWorkspace();
  const file = useRef<HTMLInputElement>(null);
  const [id, choose] = useState("");
  const [review, set] = useState<Preview>();
  const [include, toggle] = useState(false);
  const [result, done] = useState<Output<"agents.import">>();
  const [problem, fail] = useState("");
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
      if (f.size > maxSize) throw new Error(t("Choose a file smaller than 2 MB."));
      const bundle = readAgentFile(
        f.name,
        new TextDecoder("utf-8", { fatal: true }).decode(await f.arrayBuffer()),
      );
      if (mounted.current) set({ bundle, mode: /\.json$/i.test(f.name) ? "import" : "profile" });
    });
  const selected = team.find((a) => a.id === id);
  const preview = () =>
    attempt(async () => {
      if (!selected?.id) return;
      const bundle = await call("agents.export", { ids: [selected.id] });
      if (!mounted.current) return;
      if (bundle.agents.length !== 1) throw new Error(t("The team changed. Select the agent again."));
      checkText(JSON.stringify(bundle));
      set({ bundle, mode: "download" });
    });
  const download = review?.mode === "download";
  const target = review && transferCopy(review.bundle, include);
  const ready = target?.agents.every(
    ({ agent }) => agent.name?.trim() && (review?.mode !== "profile" || agent.instructions?.trim()),
  );
  const finish = () =>
    attempt(async () => {
      if (!target || !ready || result) return;
      const text = JSON.stringify(target, null, 2);
      checkText(text);
      if (download) {
        const href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
        const name = (target.agents[0]?.agent.name ?? "")
          .replace(/[^\p{L}\p{N} -]+/gu, "")
          .trim()
          .slice(0, 60);
        Object.assign(document.createElement("a"), {
          href,
          download: (name || "Chausar") + ".agent.json",
        }).click();
        window.setTimeout(() => URL.revokeObjectURL(href), 10000);
        close();
      } else {
        const imported = await call("agents.import", { bundle: target });
        if (mounted.current) done(imported);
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
              ? t("Review download")
              : t("Review import")
            : t("Import or export agents")
      }
      actions={
        result ? (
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
                ? t("Download agent")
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
                  "Choose a Chausar agent file, a Hermes SOUL.md, AGENTS.md or another text profile. Read and edit it before adding anyone.",
                )}
              </p>
              <input
                ref={file}
                aria-label={t("Agent file")}
                className="hidden"
                type="file"
                accept=".json,.md,.txt"
                onChange={(e) => {
                  const f = e.target.files?.[0];
                  e.target.value = "";
                  if (f) void open(f);
                }}
              />
              <Button icon={Upload} disabled={busy} onClick={() => file.current?.click()}>
                {t("Choose agent file")}
              </Button>
            </section>
            {team.length > 0 && (
              <section className="flex flex-col items-start gap-3 rounded-xl border border-line p-4">
                <h3 className="font-semibold">{t("Take an agent with you")}</h3>
                <div className="w-full">
                  <Field label={t("Agent to export")}>
                    <Select
                      value={id}
                      onChange={choose}
                      placeholder={t("Choose an agent")}
                      options={team.map((a) => ({ value: a.id, label: agentName(a) }))}
                    />
                  </Field>
                </div>
                <Button icon={Download} busy={busy} disabled={!selected} onClick={preview}>
                  {t("Review download")}
                </Button>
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
            {review.mode !== "profile" && (
              <Checkbox
                label={t("Include model, tool and skill settings")}
                checked={include}
                onChange={toggle}
              />
            )}
            <div className="rounded-lg bg-inner p-3 text-sm text-fg2">
              {include
                ? t(
                    "Empty tool or skill lists use workspace defaults. Imported skills wait for review. Import removes browser access, network access and extra folders.",
                  )
                : t(
                    "Profile only. The new agent uses the workspace AI and core tools, starts by suggesting changes and has no assigned skills. No folders or browser profiles come with it.",
                  )}
            </div>
            {target?.agents.map(({ agent, skills }, i) => {
              const patch = (fields: Partial<typeof agent>) =>
                set({
                  ...review,
                  bundle: {
                    ...review.bundle,
                    agents: review.bundle.agents.map((a, n) =>
                      i === n ? { ...a, agent: { ...a.agent, ...fields } } : a,
                    ),
                  },
                });
              return (
                <section key={i} className="flex flex-col gap-3 border-t pt-3">
                  <Field label={t("Name")}>
                    <Input
                      disabled={busy}
                      value={agent.name ?? ""}
                      onChange={(e) => patch({ name: e.target.value })}
                    />
                  </Field>
                  {agent.role && <p className="text-sm wrap-anywhere">{agent.role}</p>}
                  {agent.description && <p className="text-sm wrap-anywhere">{agent.description}</p>}
                  <Field label={t("Instructions")}>
                    <Textarea
                      disabled={busy}
                      rows={6}
                      value={agent.instructions ?? ""}
                      onChange={(e) => patch({ instructions: e.target.value })}
                    />
                  </Field>
                  {agent.personality && (
                    <p className="text-sm wrap-anywhere whitespace-pre-wrap">{agent.personality}</p>
                  )}
                  {agent.wait_for_ai && (
                    <p className="text-sm text-fg2">
                      {t("{name} will not switch accounts automatically.", {
                        name: agent.name || t("Agent"),
                      })}
                    </p>
                  )}
                  {include && (
                    <div className="rounded-md border p-3 text-sm wrap-anywhere">
                      <p>
                        {t("AI · {name}", {
                          name:
                            [agent.provider_id, agent.model].filter(Boolean).join(" · ") ||
                            t("Workspace default"),
                        })}
                      </p>
                      <p>
                        {t("Tools · {names}", { names: agent.tools?.join(", ") || t("Workspace default") })}
                      </p>
                      <p>
                        {t("Skills · {names}", {
                          names:
                            skills?.[0] === "@none"
                              ? t("None")
                              : skills?.join(", ") || t("Workspace default"),
                        })}
                      </p>
                    </div>
                  )}
                </section>
              );
            })}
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
