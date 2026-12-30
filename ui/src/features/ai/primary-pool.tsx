import { useState } from "react";
import type { Choice } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Section } from "@/kit";
import { effortWords } from "./model-pick";

type Pool = {
  revision: string;
  enabled: boolean;
  available: boolean;
  logins: {
    choice: Choice;
    name: string;
    account?: string | null;
    revision: string;
    remaining?: number | null;
    approved: boolean;
  }[];
};

type PoolOperations = {
  "agents.ai_pool": { input: { id: string }; output: Pool };
  "agents.set_ai_pool": { input: { id: string; revision: string; reviewed: string[] }; output: Pool };
};

declare module "@/contracts" {
  interface Ops extends PoolOperations {}
}

export function PrimaryPool({ id }: { id: string }) {
  const supported = useHasAll(["agents.ai_pool", "agents.set_ai_pool"]);
  return supported ? <Accounts key={id} id={id} /> : null;
}

function Accounts({ id }: { id: string }) {
  const read = useOp(
    "agents.ai_pool",
    { id },
    { topics: ["agents", "providers", "workspaces"], every: 30000 },
  );
  const [edit, setEdit] = useState<{ revision: string; selected: string[] }>();
  const save = useAction("agents.set_ai_pool", {
    quiet: true,
    onSuccess: () => {
      setEdit(undefined);
      void read.refetch();
    },
  });
  const pool = read.data;
  if (read.error?.code === "denied") return null;
  if (read.error) return <ErrorNote error={read.error} onRetry={() => void read.refetch()} />;
  if (!pool || (!pool.enabled && pool.logins.length < 2 && !edit)) return null;
  const usual = pool.logins[0];
  const canEdit = pool.available && pool.logins.length >= 2;
  const stale = !!edit && edit.revision !== pool.revision;
  const selected = pool.logins.filter((p) => !stale && edit?.selected.includes(p.revision));
  const busy = save.isPending || read.isFetching;
  const change = (reviewed: string[]) => save.mutate({ id, revision: pool.revision, reviewed });
  return (
    <Section title={t("First account for new chats")}>
      <div className="space-y-3 text-sm">
        {(!pool.enabled || (pool.available && usual?.approved)) && (
          <p className="font-medium">
            {pool.enabled ? t("Automatic choice is on") : t("Automatic choice is off")}
          </p>
        )}
        <p className="text-fg2">
          {t(
            "For new one-to-one chats you start, use the approved account with the most allowance left. The chat keeps that account. You can still choose an AI in the chat.",
          )}
        </p>
        <p className="text-fg2">
          {t(
            "Chausar skips empty limits and readings a minute old or missing. Ties follow the order below. If none qualify, refresh limits in AI settings or choose an AI yourself.",
          )}
        </p>
        {(!pool.available || !usual) && (
          <p role="status">
            {t(
              "Automatic choice is paused. Use the usual AI, allow switching and check access to at least two matching accounts.",
            )}
          </p>
        )}
        {pool.enabled && usual && !usual.approved && (
          <p role="alert">{t("The usual account changed. Review the accounts again.")}</p>
        )}
        {pool.enabled &&
          pool.available &&
          usual?.approved &&
          !pool.logins.some((p) => p.approved && p.remaining) && (
            <p role="status">
              {t(
                "No approved account has a current reading with room left. Choose an AI in the chat to continue.",
              )}
            </p>
          )}
        {usual && (
          <p className="font-medium wrap-anywhere">
            {[usual.choice.model, usual.choice.effort && t(effortWords[usual.choice.effort])]
              .filter(Boolean)
              .join(" · ")}
          </p>
        )}
        <ul className="space-y-2">
          {pool.logins.map((p) => (
            <li key={p.revision} className="wrap-anywhere">
              {edit ? (
                <Checkbox
                  label={t("Allow {name} to receive new chats", { name: p.name })}
                  checked={selected.includes(p)}
                  disabled={busy || stale}
                  onChange={(yes) =>
                    setEdit({
                      ...edit,
                      selected: yes
                        ? [...edit.selected, p.revision]
                        : edit.selected.filter((r) => r !== p.revision),
                    })
                  }
                />
              ) : (
                <span>{[p.name, p.approved && t("Approved")].filter(Boolean).join(" · ")}</span>
              )}
              <div className="text-xs text-fg2">
                {[
                  p.account,
                  p === usual && t("Usual account"),
                  p.remaining == null
                    ? t("No current reading")
                    : t("{left}% left at last check", { left: p.remaining / 100 }),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </div>
            </li>
          ))}
        </ul>
        {edit && (
          <p>
            {t(
              "Choose the usual account and at least one more. Each can receive this agent’s new chats and work context automatically. Charges may apply. Backups stay off in these chats.",
            )}
          </p>
        )}
        {stale && <p role="alert">{t("Accounts changed. Cancel and review them again.")}</p>}
        <div className="flex flex-wrap gap-2">
          {edit ? (
            <>
              <Button
                size="sm"
                disabled={save.isPending}
                onClick={() => {
                  setEdit(undefined);
                  save.reset();
                }}
              >
                {t("Cancel")}
              </Button>
              <Button
                size="sm"
                kind="primary"
                disabled={
                  busy || stale || !canEdit || selected.length < 2 || !usual || !selected.includes(usual)
                }
                onClick={() => change(selected.map((p) => p.revision))}
              >
                {t("Use selected accounts")}
              </Button>
            </>
          ) : (
            <>
              {canEdit && (
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => setEdit({ revision: pool.revision, selected: [] })}
                >
                  {t("Review accounts")}
                </Button>
              )}
              {pool.enabled && (
                <Button size="sm" disabled={busy} onClick={() => change([])}>
                  {t("Turn off for new chats")}
                </Button>
              )}
            </>
          )}
        </div>
        {save.error && <ErrorNote error={save.error} onRetry={() => void read.refetch()} />}
      </div>
    </Section>
  );
}
