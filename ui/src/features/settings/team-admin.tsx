import { useEffect, useState } from "react";
import type { AdminCandidate as Candidate } from "@/contracts";
import { useCall, useCurrentServer, useEvents, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { useNarrow } from "@/shell/layout";
import { Button, Dialog, Section, Time, Waiting } from "@/kit";
import { HistoryFeed } from "./access-history";
import {
  AdminScope,
  availableTargets,
  canUseLegacyGrant,
  chosenTargets,
  grants,
  retainedChoices,
  type Choices,
  type Review,
  type Target,
} from "./team-admin-scope";
import { TeamAgentLimits } from "./team-agent-limits";

export function TeamAdmin() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const workspace = useWorkspace();
  const server = useCurrentServer();
  const status = useStatus();
  if (status.state !== "online" || me.error || !me.data) return <Waiting />;
  const host = me.data.host_owner === true;
  if (!host && !me.data.may?.includes("team_access.history")) {
    return <p>{t("Open this team on the owner’s computer to choose an admin.")}</p>;
  }
  const manager = me.data.may?.includes("team_access.limit") === true;
  return (
    <Access
      key={JSON.stringify([server.id, workspace.id, me.data.device_id, host, manager])}
      host={host}
      manager={manager}
    />
  );
}

function Access({ host, manager }: { host: boolean; manager: boolean }) {
  const call = useCall();
  const narrow = useNarrow();
  const Heading = narrow ? "h2" : "h3";
  const workspace = useWorkspace();
  const [review, setReview] = useState<Review | null>();
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [editing, setEditing] = useState(false);
  const [choice, choose] = useState<Candidate | null>();
  const [choices, setChoices] = useState<Choices>({});
  const [reader, setReader] = useState(false);
  const [preview, setPreview] = useState(false);
  const options = choice && review ? availableTargets(review, choice) : [];
  const scoped = !reader && options.length > 0;
  const selected = chosenTargets(options, choices);
  const prior = review?.current_targets;
  const unchanged =
    !!choice &&
    review?.current === choice.device_id &&
    !!prior &&
    selected.length === prior.length &&
    selected.every((d, i) => {
      const old = prior[i];
      return (
        old &&
        d.revision === old.revision &&
        d.device_id === old.device_id &&
        d.agents.length === old.agents.length &&
        d.agents.every((agent, j) => agent.id === old.agents[j]?.id)
      );
    });
  const start = (candidate: Candidate | null, historyOnly = false) => {
    setReader(historyOnly);
    setChoices(
      candidate && review && candidate.device_id === review.current
        ? retainedChoices(availableTargets(review, candidate), review.current_targets ?? [])
        : {},
    );
    setPreview(false);
    choose(candidate);
  };
  const [busy, setBusy] = useState(false);
  const refresh = () => {
    setReview(undefined);
    setError(false);
    choose(undefined);
    setAttempt((n) => n + 1);
  };
  useEvents((event) => {
    // Another owner window or a change to the device can end the grant.
    // Never swap the revision underneath an open confirmation.
    if (!host || busy || choice !== undefined || event.topic !== "devices") return;
    if (event.kind.startsWith("team_admin_")) refresh();
  });
  useEffect(() => {
    if (!host) return;
    const request = new AbortController();
    const load = async () => {
      const result = await call("devices.review_team_admin", {}, request.signal);
      if (request.signal.aborted) return;
      if (result && result.workspace_id !== workspace.id) {
        setError(true);
        return;
      }
      setReview(result);
    };
    void load().catch(() => {
      if (!request.signal.aborted) setError(true);
    });
    return () => request.abort();
  }, [call, host, workspace.id, attempt]);

  const save = async () => {
    if (!review || choice === undefined || busy) return;
    if (choice && !reader && !scoped && !canUseLegacyGrant(review, choice)) return;
    setBusy(true);
    try {
      if (scoped && (!preview || !selected.length)) return;
      const input = {
        revision: review.revision,
        device_id: choice?.device_id,
        history_only: reader || undefined,
        targets: scoped ? grants(selected) : undefined,
      };
      await call("devices.set_team_admin", input);
      refresh();
    } catch {
      choose(undefined);
      setError(true);
    } finally {
      setBusy(false);
    }
  };
  const current = review?.candidates.find((c) => c.device_id === review.current);
  const endLabel = review?.history_only ? t("End history access") : t("End admin access");
  const reviewLabel = reader ? t("Review history access") : t("Review admin access");
  const confirmLabel = reader ? t("Allow history reading") : t("Give admin access");
  return (
    <Section title={narrow ? undefined : t("Team admin")}>
      <div className="space-y-4 wrap-anywhere">
        <div className="flex items-center justify-between gap-2">
          <Heading className="font-semibold">{workspace.name}</Heading>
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
                    "Choose one confirmed member device with both team workspaces and unrestricted agent access here. Only one device can hold this grant at a time.",
                  )}
                </p>
                <p role="status" className="font-medium">
                  {current
                    ? review.history_only
                      ? t("Can read history only · {name}", { name: current.member })
                      : t("Current team admin · {name}", { name: current.member })
                    : t("No team admin assigned")}
                </p>
                {review.history_only && <p>{t("End history access before choosing a team admin.")}</p>}
                {review.candidates.map((c) => (
                  <div
                    key={c.device_id}
                    className="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2"
                  >
                    <Device candidate={c} />
                    <div className="flex flex-wrap gap-2">
                      {review.history_only !== undefined && !(review.history_only && c === current) && (
                        <Button onClick={() => start(c, true)}>{t("Review history access")}</Button>
                      )}
                      {!review.history_only &&
                        (c === current ? (
                          !!availableTargets(review, c).length && (
                            <Button onClick={() => start(c)}>{t("Change admin access")}</Button>
                          )
                        ) : canUseLegacyGrant(review, c) || availableTargets(review, c).length ? (
                          <Button onClick={() => start(c)}>{t("Review admin access")}</Button>
                        ) : (
                          <p>{t("Check the member’s devices in Phones and computers.")}</p>
                        ))}
                      {c === current && <Button onClick={() => start(null)}>{endLabel}</Button>}
                    </div>
                  </div>
                ))}
                {!review.candidates.length && (
                  <p>{t("Check the member’s devices in Phones and computers.")}</p>
                )}
                {choice !== undefined && (
                  <Dialog
                    open
                    title={choice ? reviewLabel : endLabel}
                    onOpenChange={(open) => {
                      if (!open && !busy) choose(undefined);
                    }}
                    actions={
                      <>
                        <Button disabled={busy} onClick={() => choose(undefined)}>
                          {t("Cancel")}
                        </Button>
                        {scoped && preview && (
                          <Button disabled={busy} onClick={() => setPreview(false)}>
                            {t("Back")}
                          </Button>
                        )}
                        {scoped && !preview ? (
                          <Button
                            kind="primary"
                            disabled={!selected.length || unchanged}
                            onClick={() => setPreview(true)}
                          >
                            {t("Review changes")}
                          </Button>
                        ) : (
                          <Button kind="danger" busy={busy} onClick={() => void save()}>
                            {choice ? confirmLabel : endLabel}
                          </Button>
                        )}
                      </>
                    }
                  >
                    {choice && scoped && !preview ? (
                      <div className="space-y-3 wrap-anywhere">
                        <h3 className="font-semibold">{review.workspace_name}</h3>
                        <Device candidate={choice} />
                        <AdminScope targets={options} edit={{ choices, change: setChoices }} />
                        {unchanged && <p role="status">{t("No change")}</p>}
                      </div>
                    ) : (
                      <AdminDecision
                        current={current}
                        wasReader={review.history_only}
                        reader={reader}
                        choice={choice}
                        workspace={review.workspace_name}
                        prior={review.current_targets}
                        targets={scoped ? selected : undefined}
                      />
                    )}
                  </Dialog>
                )}
              </>
            )}
            {!host && !manager && (
              <p>{t("You can read this team’s access history. You cannot change anyone’s access.")}</p>
            )}
            {!host && manager && (
              <>
                <p>
                  {t(
                    "You can lower the agent limits the owner chose. Only the owner can raise limits, change roles or invite people.",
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
            {!host || review ? (
              <>
                <Heading className="font-semibold">{t("Access history")}</Heading>
                <p className="text-sm text-fg2">
                  {t(
                    "Up to 500 changes for confirmed team devices in this shared workspace, newest first. Earlier server records stay with the owner.",
                  )}
                </p>
                <HistoryFeed key={attempt} team />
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
  wasReader,
  reader,
  choice,
  workspace,
  prior,
  targets,
}: {
  prior?: Target[] | null;
  targets?: Target[];
  current?: Candidate;
  wasReader?: boolean;
  reader?: boolean;
  choice: Candidate | null;
  workspace: string;
}) {
  return (
    <div className="space-y-3 wrap-anywhere">
      <h3 className="font-semibold">{workspace}</h3>
      {current && wasReader && (
        <>
          <p>{t("This device loses access to team history and keeps its member access.")}</p>
          <Device candidate={current} />
        </>
      )}
      {current && !wasReader && (
        <>
          <p>
            {!reader && choice?.device_id === current.device_id
              ? t("The new choices replace this device’s previous admin access.")
              : t("This device loses admin access and keeps its member access.")}
          </p>
          <Device candidate={current} />
          {prior ? (
            <>
              <p>{t("Previous choices at the time of approval")}</p>
              <AdminScope targets={prior} />
            </>
          ) : (
            <p>
              {t("Previous access covered all confirmed devices used by {name}.", { name: current.teammate })}
            </p>
          )}
          <p>{t("Ending admin access does not undo earlier restrictions.")}</p>
        </>
      )}
      {choice && reader && (
        <>
          <Device candidate={choice} />
          <p>
            {t(
              "This device can read the latest 500 access changes for confirmed team devices here, including earlier changes and any made later.",
            )}
          </p>
          <p>
            {t(
              "The history shows team members, devices, roles and agent access. It leaves out private workspaces and other businesses. This gives no power to change access.",
            )}
          </p>
          <p>
            {t(
              "Renaming this device, changing its role or workspaces, or restricting its agents here ends history access.",
            )}
          </p>
        </>
      )}
      {choice && !reader && (
        <>
          <p>{t("This device gets team admin access.")}</p>
          <Device candidate={choice} />
          {targets ? (
            <>
              <p>
                {t(
                  "It can read the last 500 shared access changes and lower only these levels, down to no access.",
                )}
              </p>
              <AdminScope targets={targets} />
              <p>
                {t(
                  "The first device limit also hides future agents, blocks workspace files and caps access at today’s levels. Open work may stop.",
                )}
              </p>
            </>
          ) : (
            <p>
              {t(
                "It can read the last 500 shared access changes and lower any agent level on all confirmed devices used by {name} here. This includes agents and devices added later.",
                { name: choice.teammate },
              )}
            </p>
          )}
          <p>
            {t(
              "It cannot raise limits, invite people, change roles, let agents manage other agents or take ownership. This gives no access to private chats or saved sign-ins.",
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
