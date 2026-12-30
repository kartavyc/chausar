import { useEffect, useState } from "react";
import type { AccessChange, Done } from "@/contracts";
import { useCall, useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Input, Section, Time, Waiting } from "@/kit";
import { HistoryEntries, historyKinds } from "./access-history";
import { TeamAgentLimits } from "./team-agent-limits";

type Candidate = {
  member: string;
  teammate: string;
  device_id: string;
  device_name: string;
  platform?: string | null;
  created_at: number;
};
type Review = {
  revision: string;
  workspace_id: string;
  workspace_name: string;
  current?: string | null;
  candidates: Candidate[];
};

const useTeamCall = useCall as unknown as () => {
  (
    op: "devices.review_team_admin",
    input: Record<string, never>,
    signal: AbortSignal,
  ): Promise<Review | null>;
  (op: "devices.set_team_admin", input: { revision: string; device_id?: string }): Promise<Done>;
  (op: "team_access.history", input: Record<string, never>, signal: AbortSignal): Promise<AccessChange[]>;
};

export function TeamAdmin() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const workspace = useWorkspace();
  const server = useCurrentServer();
  const status = useStatus();
  if (status.state !== "online" || me.error || !me.data) return <Waiting />;
  const host = me.data.host_owner === true;
  if (!host && !me.data.may?.includes("team_access.limit")) {
    return <p>{t("Open this team on the owner’s computer to choose an admin.")}</p>;
  }
  return <Access key={JSON.stringify([server.id, workspace.id, me.data.device_id, host])} host={host} />;
}

function Access({ host }: { host: boolean }) {
  const call = useTeamCall();
  const workspace = useWorkspace();
  const [review, setReview] = useState<Review | null>();
  const [changes, setChanges] = useState<AccessChange[]>();
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [editing, setEditing] = useState(false);
  const [choice, choose] = useState<Candidate | null>();
  const [busy, setBusy] = useState(false);
  const [search, setSearch] = useState("");
  const refresh = () => {
    setReview(undefined);
    setChanges(undefined);
    setError(false);
    choose(undefined);
    setAttempt((n) => n + 1);
  };
  useEffect(() => {
    const request = new AbortController();
    const load = async () => {
      if (host) {
        const result = await call("devices.review_team_admin", {}, request.signal);
        if (request.signal.aborted) return;
        if (result && result.workspace_id !== workspace.id) {
          setError(true);
          return;
        }
        setReview(result);
        if (!result) return;
      }
      const rows = await call("team_access.history", {}, request.signal);
      if (!request.signal.aborted) setChanges(rows);
    };
    void load().catch(() => {
      if (!request.signal.aborted) setError(true);
    });
    return () => request.abort();
  }, [call, host, workspace.id, attempt]);

  const save = async () => {
    if (!review || choice === undefined || busy) return;
    setBusy(true);
    try {
      await call("devices.set_team_admin", { revision: review.revision, device_id: choice?.device_id });
      refresh();
    } catch {
      choose(undefined);
      setError(true);
    } finally {
      setBusy(false);
    }
  };
  const current = review?.candidates.find((c) => c.device_id === review.current);
  return (
    <Section title={t("Team admin")}>
      <div className="space-y-4 wrap-anywhere">
        <div className="flex items-center justify-between gap-2">
          <h3 className="font-semibold">{workspace.name}</h3>
          <Button size="sm" disabled={busy} onClick={refresh}>
            {t("Refresh")}
          </Button>
        </div>
        {error ? (
          <p role="alert">{t("Could not confirm team access. Refresh before making another change.")}</p>
        ) : review === null ? (
          <p>{t("Open the shared workspace of a saved team to choose an admin.")}</p>
        ) : (
          <>
            {host && review && (
              <>
                <p>
                  {t(
                    "Choose one confirmed member device with both team workspaces and unrestricted agent access here. Other devices keep their current rights.",
                  )}
                </p>
                <p role="status" className="font-medium">
                  {current
                    ? t("Current team admin · {name}", { name: current.member })
                    : t("No team admin assigned")}
                </p>
                {review.candidates.map((c) => (
                  <div
                    key={c.device_id}
                    className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2"
                  >
                    <Device candidate={c} />
                    {c.device_id === review.current ? (
                      <Button onClick={() => choose(null)}>{t("End admin access")}</Button>
                    ) : (
                      <Button onClick={() => choose(c)}>{t("Review admin access")}</Button>
                    )}
                  </div>
                ))}
                {!review.candidates.length && (
                  <p>{t("Check the member’s devices in Phones and computers.")}</p>
                )}
                {choice !== undefined && (
                  <Dialog
                    open
                    title={choice ? t("Review admin access") : t("End admin access")}
                    onOpenChange={(open) => {
                      if (!open && !busy) choose(undefined);
                    }}
                    actions={
                      <>
                        <Button disabled={busy} onClick={() => choose(undefined)}>
                          {t("Cancel")}
                        </Button>
                        <Button kind="danger" busy={busy} onClick={() => void save()}>
                          {choice ? t("Give admin access") : t("End admin access")}
                        </Button>
                      </>
                    }
                  >
                    <AdminDecision current={current} choice={choice} workspace={review.workspace_name} />
                  </Dialog>
                )}
              </>
            )}
            {!host && (
              <>
                <p>
                  {t(
                    "You can lower the other teammate’s agent limits here. Only the owner can raise limits, change roles or invite people.",
                  )}
                </p>
                <Button onClick={() => setEditing(true)}>{t("Review teammate access")}</Button>
                {editing && (
                  <TeamAgentLimits
                    target={{ workspace_id: workspace.id, delegated: true }}
                    close={() => {
                      setEditing(false);
                      refresh();
                    }}
                  />
                )}
              </>
            )}
            {changes ? (
              <>
                <h3 className="font-semibold">{t("Access history")}</h3>
                <p className="text-sm text-fg2">
                  {t(
                    "Up to 500 changes for confirmed team devices in this shared workspace, newest first. Earlier server records stay with the owner.",
                  )}
                </p>
                <Input
                  type="search"
                  aria-label={t("Search access history")}
                  placeholder={t("Search access history")}
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                />
                <HistoryEntries
                  changes={changes}
                  kinds={historyKinds()}
                  filter="all"
                  term={search.trim().toLocaleLowerCase()}
                />
              </>
            ) : (
              <Waiting />
            )}
          </>
        )}
      </div>
    </Section>
  );
}

function Device({ candidate: c }: { candidate: Candidate }) {
  return (
    <div>
      <p className="font-medium">
        <bdi>{c.member}</bdi> · <bdi>{c.device_name}</bdi>
      </p>
      <p className="text-sm text-fg2">
        {c.platform && (
          <>
            <bdi>{c.platform}</bdi> ·{" "}
          </>
        )}
        <Time at={c.created_at} /> · {c.device_id.slice(-6)}
      </p>
    </div>
  );
}

export function AdminDecision({
  current,
  choice,
  workspace,
}: {
  current?: Candidate;
  choice: Candidate | null;
  workspace: string;
}) {
  return (
    <div className="space-y-3 wrap-anywhere">
      <h3 className="font-semibold">{workspace}</h3>
      {current && (
        <>
          <p>{t("This device loses admin access and keeps its member access.")}</p>
          <Device candidate={current} />
        </>
      )}
      {choice && (
        <>
          <p>{t("This device gets team admin access.")}</p>
          <Device candidate={choice} />
          <p>
            {t(
              "It can read the last 500 shared access changes and lower agent limits on every confirmed device used by {name} here.",
              { name: choice.teammate },
            )}
          </p>
          <p>
            {t(
              "It cannot raise limits, invite people, change roles or take ownership. This gives no access to private chats or saved sign-ins.",
            )}
          </p>
          <p>
            {t(
              "Renaming this device, changing its role or workspaces, or restricting its agents here ends admin access.",
            )}
          </p>
        </>
      )}
      <p>{t("Affected devices reconnect immediately.")}</p>
    </div>
  );
}
