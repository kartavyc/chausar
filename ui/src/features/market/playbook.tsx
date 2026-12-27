import { useDeferredValue, useEffect, useState } from "react";
import { useAction, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Field, Input, Load, Select, StateLabel, Status, Textarea } from "@/kit";
import { effectWords } from "@/features/connections/words";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { type Detail, optionLabel } from "./words";

export type Question = {
  id: string;
  question: string;
  help?: string | null;
  kind: string;
  options?: string[] | null;
  choices?: {
    connection_id: string;
    label: string;
    connector: string;
    account?: { email?: string | null; name?: string | null } | null;
  }[];
};

export function playbookSource(d: Detail) {
  const about = d.about as { path?: string; files?: Record<string, string> } | null;
  return about?.files ? { files: about.files } : { path: about?.path ?? "" };
}

/**
 * A business playbook installs through its own operations: its onboarding questions, the
 * permissions in plain words, what its author could not confirm, then the owner's yes to exactly
 * these files and answers.
 */
export function PlaybookDialog({ d, onClose }: { d: Detail; onClose: () => void }) {
  const source = playbookSource(d);
  const shared_source = d.source.kind === "shared" ? d.source.id : undefined;
  // Kept for this window, so answers survive leaving to connect an account, or a resize.
  const memo = JSON.stringify([
    "chausar.playbook",
    useCurrentServer().id,
    useWorkspace().id,
    d.id,
    d.version,
    // An imported edition can share its id and version with another file or the built-in copy.
    // Never prefill its mailbox or owner details from a different package.
    d.source.id,
    d.content,
  ]);
  const [given, setGiven] = useState<Record<string, { kind: string; text: string }>>(() => {
    try {
      return JSON.parse(sessionStorage.getItem(memo) ?? "{}");
    } catch {
      return {};
    }
  });
  useEffect(() => sessionStorage.setItem(memo, JSON.stringify(given)), [memo, given]);
  // Settings that come filled in: shown so the owner can change them, and always sent, so what
  // runs is what was shown.
  const settings = d.values.filter((v) => v.default !== undefined && v.default !== null);
  const filled = Object.fromEntries(settings.map((v) => [v.name, v.default]));
  const asked = useDeferredValue(given);
  const answers = { ...filled, ...typed(asked) };
  const topics = ["connections", "playbooks"];
  // The questions stay put while they are answered: the full list, with fresh account choices.
  const all = useOp("playbooks.preview", { ...source, answers: {} }, { topics });
  const preview = useOp("playbooks.preview", { ...source, answers }, { keep: true, topics });
  const install = useAction("playbooks.install", { onSuccess: () => sessionStorage.removeItem(memo) });
  const activate = useAction("playbooks.activate");
  const done = install.data;
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && onClose()}
      title={done ? t("{title} is installed", { title: d.title }) : t("Start {title}", { title: d.title })}
      actions={
        done ? (
          <>
            {(activate.data ?? done).state !== "active" && (
              <Button
                busy={activate.isPending}
                onClick={() => activate.mutate({ installation: done.installation })}
              >
                {t("Turn it on")}
              </Button>
            )}
            <Button
              kind="primary"
              onClick={() => {
                onClose();
                go(`/market/business/${done.installation}`);
              }}
            >
              {t("Open it")}
            </Button>
          </>
        ) : (
          <>
            <Button kind="ghost" onClick={onClose}>
              {t("Not now")}
            </Button>
            <Button
              kind="primary"
              busy={install.isPending}
              why={
                !preview.data || asked !== given || preview.isPlaceholderData
                  ? t("Reading it")
                  : preview.data.questions.length > 0
                    ? t("Answer the questions first")
                    : preview.data.invalid.length > 0 ||
                        preview.data.plan.refusals.length > 0 ||
                        !preview.data.compatible
                      ? t("It cannot be installed as it is")
                      : undefined
              }
              onClick={() =>
                preview.data &&
                install.mutate({ ...source, shared_source, answers, fingerprint: preview.data.fingerprint })
              }
            >
              {t("Install")}
            </Button>
          </>
        )
      }
    >
      {done ? (
        <div className="flex flex-col gap-3">
          <StateLabel state={(activate.data ?? done).state} />
          <p className="text-fg2">{said((activate.data ?? done).explain)}</p>
          {done.first_delivery.length > 0 && (
            <>
              <p className="font-medium">{t("Before the first delivery")}</p>
              <ul className="list-disc space-y-1 pl-5 text-fg2">
                {done.first_delivery.map((x) => (
                  <li key={x}>{x}</li>
                ))}
              </ul>
            </>
          )}
        </div>
      ) : (
        <Load query={preview} rows={5}>
          {(p) => (
            <div className="flex flex-col gap-5">
              <p className="text-fg2">{p.summary}</p>
              {((all.data?.questions ?? p.questions) as Question[]).map((q) => (
                <Ask
                  key={q.id}
                  q={q}
                  value={given[q.id]?.text ?? ""}
                  set={(v) => setGiven((a) => ({ ...a, [q.id]: { kind: q.kind, text: v } }))}
                  connect={() => {
                    // The account the playbook says it needs; without one named, the list of them.
                    const need = p.plan.connections.find((c) => !c.optional) ?? p.plan.connections[0];
                    if (need) openPanel("connector", need.connector);
                    else go("/connections");
                  }}
                />
              ))}
              {settings.length > 0 && (
                <details className="rounded-md border border-line px-3 py-2">
                  <summary className="cursor-pointer font-medium">
                    {t("Settings you can change ({n})", { n: settings.length })}
                  </summary>
                  <div className="mt-3 flex flex-col gap-4">
                    {settings.map((v) => (
                      <Ask
                        key={v.name}
                        q={{
                          id: v.name,
                          question: v.question,
                          help: v.help,
                          kind: v.kind ?? "text",
                          options: v.options,
                        }}
                        value={given[v.name]?.text ?? String(v.default)}
                        set={(x) =>
                          setGiven((a) => ({ ...a, [v.name]: { kind: v.kind ?? "text", text: x } }))
                        }
                        connect={() => go("/connections")}
                      />
                    ))}
                  </div>
                </details>
              )}
              {p.plan.economics.length > 0 && (
                <details className="rounded-md border border-line px-3 py-2">
                  <summary className="cursor-pointer font-medium">
                    {t("Estimates based on your answers")}
                  </summary>
                  <dl className="mt-3 space-y-2">
                    {p.plan.economics.map((e) => (
                      <div className="flex flex-wrap justify-between gap-1" key={e.id}>
                        <dt>{e.label}</dt>
                        <dd className="nums text-fg2">
                          {e.value != null
                            ? [e.value, e.unit].join(" ")
                            : e.problem
                              ? said(e.problem)
                              : t("Answer the questions first")}
                        </dd>
                      </div>
                    ))}
                  </dl>
                </details>
              )}
              {p.invalid.map((x) => (
                <Status key={x} tone="trouble">
                  {said(x)}
                </Status>
              ))}
              {p.plan.refusals.map((x) => (
                <Status key={x} tone="trouble">
                  {said(x)}
                </Status>
              ))}
              {p.plan.grants.length > 0 && (
                <div>
                  <p className="mb-1 font-medium">{t("What it may do")}</p>
                  <ul className="list-disc space-y-1 pl-5 text-fg2">
                    {p.plan.grants.map((g) => (
                      <li key={`${g.title}-${g.who}`}>{said(g.says)}</li>
                    ))}
                  </ul>
                </div>
              )}
              {p.plan.outside.length > 0 && (
                <details>
                  <summary className="cursor-pointer font-medium">
                    {t("Actions outside Chausar ({n})", { n: p.plan.outside.length })}
                  </summary>
                  <ul className="mt-2 space-y-2">
                    {p.plan.outside.map((x) => (
                      <li key={x.tool}>
                        <span className="font-medium">{effectWords(x.effect)}</span> ·{" "}
                        {x.asks ? t("Asks you first") : t("Allowed by the plan")}
                        <p className="text-sm text-fg2">{[x.tool, ...x.used_by].join(" · ")}</p>
                      </li>
                    ))}
                  </ul>
                </details>
              )}
              {p.check_before_relying.length > 0 && (
                <div>
                  <p className="mb-1 font-medium">{t("Check before relying on it")}</p>
                  <ul className="list-disc space-y-1 pl-5 text-fg2">
                    {p.check_before_relying.map((x) => (
                      <li key={x}>{x}</li>
                    ))}
                  </ul>
                </div>
              )}
              {!p.compatible && <Status tone="trouble">{t("It needs a newer Chausar.")}</Status>}
            </div>
          )}
        </Load>
      )}
    </Dialog>
  );
}

/** One question, with the control that takes its kind of answer. A plan that uses a playbook asks with it too. */
export function Ask({
  q,
  value,
  set,
  connect,
}: {
  q: Question;
  value: string;
  set: (v: string) => void;
  connect: () => void;
}) {
  const label = q.question;
  if (q.kind === "connection" && (q.choices ?? []).length === 0)
    return (
      <Field label={label} hint={q.help ?? undefined}>
        <div className="flex flex-wrap items-center gap-3">
          <Status tone="needs">{t("Nothing connected yet")}</Status>
          <Button size="sm" onClick={connect}>
            {t("Connect a mailbox")}
          </Button>
        </div>
        <p className="mt-1 text-sm text-mute">{t("Your answers here are kept while you connect it.")}</p>
      </Field>
    );
  if (q.kind === "connection")
    return (
      <Field label={label} hint={q.help ?? undefined}>
        <Select<string>
          value={value || null}
          onChange={set}
          options={(q.choices ?? []).map((c) => ({
            value: c.connection_id,
            // The address tells two mailboxes apart; the service's name does not.
            label: `${c.account?.email ?? c.account?.name ?? c.connection_id} (${c.label})`,
          }))}
        />
      </Field>
    );
  if (q.kind === "select" || q.kind === "boolean")
    return (
      <Field label={label} hint={q.help ?? undefined}>
        <Select<string>
          value={value || null}
          onChange={set}
          options={
            q.kind === "boolean"
              ? [
                  { value: "true", label: t("Yes") },
                  { value: "false", label: t("No") },
                ]
              : (q.options ?? []).map((o) => ({ value: o, label: optionLabel(o) }))
          }
        />
      </Field>
    );
  return (
    <Field label={label} hint={q.help ?? undefined}>
      {q.kind === "long_text" ? (
        <Textarea value={value} onChange={(e) => set(e.target.value)} />
      ) : (
        <Input
          value={value}
          inputMode={
            ["number", "integer", "money", "percent", "hours"].includes(q.kind) ? "decimal" : undefined
          }
          onChange={(e) => set(e.target.value)}
        />
      )}
    </Field>
  );
}

/** Answers as the playbook's parameters take them: numbers as numbers, yes and no as true and false. */
export function typed(given: Record<string, { kind: string; text: string }>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [id, { kind, text }] of Object.entries(given)) {
    if (!text.trim()) continue;
    if (kind === "boolean") out[id] = text === "true";
    else if (["number", "integer", "percent", "hours"].includes(kind) && !Number.isNaN(Number(text)))
      out[id] = Number(text);
    else out[id] = text;
  }
  return out;
}
