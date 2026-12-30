import { useEffect, useState } from "react";
import type { AgentLevel, DelegatedAgentReview, TeamAgentReview as OwnerReview } from "@/contracts";
import { asError, type EngineError, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select, Time } from "@/kit";
import { agentLevelOptions } from "./device-agents";
import { ScopeReview } from "./device-custom-role-review";
import type { TeamRemovalTarget } from "./team-removal";

type Levels = Record<string, AgentLevel>;
type Delegated = DelegatedAgentReview & {
  target?: string | null;
  targets?: { key: string; member: string; suffix: string }[] | null;
};
export type TeamAgentReview = OwnerReview | Delegated;
type DeviceAccess = TeamAgentReview["devices"][number];

function labelledAgents(agents: TeamAgentReview["agents"]) {
  const counts = new Map<string, number>();
  for (const agent of agents) counts.set(agent.name, (counts.get(agent.name) ?? 0) + 1);
  return agents.map((agent) => {
    const name = counts.get(agent.name) === 1 ? agent.name : agent.name + " · " + agent.id.slice(-6);
    return { ...agent, name: agent.archived ? name + " · " + t("Archived") : name };
  });
}

const strength = ["none", "view", "chat", "manage"];
export function deviceImpact(access: DeviceAccess, limits: Levels) {
  const after: Levels = {};
  let changed = !access.fixed;
  for (const [id, level] of Object.entries(access.levels)) {
    const limit = limits[id] ?? "none";
    after[id] = strength.indexOf(limit) < strength.indexOf(level) ? limit : level;
    if (after[id] !== level) changed = true;
  }
  return { after, changed };
}

export function TeamAgentImpact({ review, limits }: { review: TeamAgentReview; limits: Levels }) {
  const agents = labelledAgents(review.agents);
  const scoped = "target" in review && !!review.target;
  const labels = new Map(agentLevelOptions(true).map((o) => [o.value, o.label]));
  return (
    <div className="space-y-3">
      <p>
        {"personal_id" in review
          ? t(
              "Each device keeps its stricter limits. New agents stay hidden until you allow them. Other workspaces stay the same.",
            )
          : t("Stricter device limits stay in place. Only the owner can raise limits or allow new agents.")}
      </p>
      <p>
        {t(
          "Changed devices reconnect. Their open agent work in this workspace may stop, and workspace files will be unavailable.",
        )}
      </p>
      {review.devices.map((access) => {
        const { device, roles } = access;
        const { after, changed } = deviceImpact(access, limits);
        return (
          <section key={device.id} className="border-t border-line pt-2">
            <h3 className="font-semibold">
              {device.name} · {device.role === "viewer" ? t("Viewer") : t("Member")}
            </h3>
            <p className="text-sm text-fg2">
              {"platform" in device && device.platform && <>{device.platform} · </>}
              <Time at={device.created_at} /> · {device.id.slice(-6)}
            </p>
            {!!roles.length && (
              <p className="text-sm">
                {t("Custom roles")} · {roles.join(", ")}
              </p>
            )}
            {"personal_id" in review && "live" in access && (
              <p className="text-sm">
                {t("Open connections when checked · {count}", { count: access.live })}
              </p>
            )}
            <p className="text-sm">
              {access.includes_future ? t("Currently includes new agents") : t("New agents already hidden")}
            </p>
            <p className="my-1 font-medium">{changed ? t("After reconnecting") : t("No change")}</p>
            {scoped ? (
              <>
                <ul className="space-y-1 text-sm">
                  {agents.map((a) => (
                    <li key={a.id}>
                      <bdi>{a.name}</bdi> · {labels.get(access.levels[a.id] ?? "none")} →{" "}
                      {labels.get(after[a.id] ?? "none")}
                    </li>
                  ))}
                </ul>
                <p className="text-sm">
                  {t("Other agents keep their current levels. Other devices stay the same.")}
                </p>
              </>
            ) : (
              <ScopeReview agents={agents} before={access.levels} levels={after} />
            )}
          </section>
        );
      })}
      {"invites" in review && !!review.invites.length && (
        <section className="border-t border-line pt-2">
          <h3 className="font-semibold">{t("Unused invitations to cancel")}</h3>
          {review.invites.map((invite) => (
            <p key={invite.id}>
              {invite.name ?? t("Unnamed invitation")} · {t("Expires")} <Time at={invite.expires_at} />
            </p>
          ))}
        </section>
      )}
    </div>
  );
}

export function TeamAgentLimits({
  target,
  close,
}: {
  target: TeamRemovalTarget | { workspace_id: string; delegated: true };
  close: () => void;
}) {
  const call = useCall();
  const [attempt, setAttempt] = useState(0);
  const [review, setReview] = useState<TeamAgentReview>();
  const [selected, setSelected] = useState<string>();
  const [limits, setLimits] = useState<Levels>({});
  const [error, setError] = useState<EngineError["code"]>();
  const [stage, setStage] = useState<"edit" | "confirm" | "saving" | "done">("edit");
  const workspace = target.workspace_id;
  const delegated = "delegated" in target;
  const personal = delegated ? undefined : target.personal_id;
  const refresh = () => {
    setReview(undefined);
    setStage("edit");
    setError(undefined);
    setAttempt((n) => n + 1);
  };

  useEffect(() => {
    const request = new AbortController();
    const query =
      personal === undefined
        ? call("team_access.review", { target: selected }, request.signal)
        : call("devices.review_team_agents", { personal_id: personal }, request.signal);
    void query
      .then((result: TeamAgentReview) => {
        if (request.signal.aborted) return;
        if (
          result.workspace_id !== workspace ||
          (selected !== undefined && (!("target" in result) || result.target !== selected)) ||
          ("personal_id" in result ? result.personal_id : undefined) !== personal
        ) {
          setError("conflict");
          return;
        }
        setReview(result);
        setLimits(Object.fromEntries(result.agents.map((a) => [a.id, a.maximum])));
      })
      .catch((cause: unknown) => {
        if (!request.signal.aborted) setError(asError(cause).code);
      });
    return () => request.abort();
  }, [attempt, call, personal, workspace, selected]);

  const save = async () => {
    if (!review || stage !== "confirm") return;
    setStage("saving");
    setError(undefined);
    try {
      if (personal === undefined) {
        const input = {
          revision: review.revision,
          limits,
          target: "target" in review ? (review.target ?? undefined) : undefined,
        };
        await call("team_access.limit", input);
      } else
        await call("devices.limit_team_agents", { personal_id: personal, revision: review.revision, limits });
      setStage("done");
    } catch (cause) {
      setError(asError(cause).code);
      setStage("confirm");
    }
  };
  const scoped = review && "target" in review && review.target ? review : undefined;
  const saving = stage === "saving";
  const retry = stage === "confirm" && error === "uncertain";
  const changes = review?.devices.some((d) => deviceImpact(d, limits).changed);
  const options = agentLevelOptions(true);
  return (
    <Dialog
      open
      title={
        delegated && !review
          ? t("Review teammate access")
          : t("Review agent access for {name}", {
              name: review?.member_name ?? (delegated ? "" : target.name),
            })
      }
      onOpenChange={(open) => !open && !saving && close()}
      actions={
        <>
          <Button disabled={saving} onClick={close}>
            {stage === "done" ? t("Done") : t("Cancel")}
          </Button>
          {error && !retry && <Button onClick={refresh}>{t("Review again")}</Button>}
          {review && stage === "edit" && !error && (
            <Button kind="primary" disabled={!changes} onClick={() => setStage("confirm")}>
              {t("Review changes")}
            </Button>
          )}
          {stage === "confirm" && !error && <Button onClick={() => setStage("edit")}>{t("Back")}</Button>}
          {(saving || stage === "confirm") && (!error || retry) && (
            <Button kind="primary" busy={saving} onClick={() => void save()}>
              {retry ? t("Try the same change again") : t("Save agent limits")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        {error && (
          <p role="alert" className="text-fail">
            {retry
              ? t("Chausar did not receive a reply. You can try this same change again.")
              : delegated
                ? t(
                    "Access may have changed. Close this window and check the devices and invitations with the owner.",
                  )
                : error === "conflict"
                  ? t("Team access changed. Review the current devices and invitations.")
                  : t("Could not check agent access. Review again to continue.")}
          </p>
        )}
        {!review && !error && <p role="status">{t("Checking team access…")}</p>}
        {review && (!error || retry) && (
          <>
            <h3 className="font-semibold">{review.workspace_name}</h3>
            {stage === "done" ? (
              <p role="status">{t("Agent limits saved for {name}.", { name: review.member_name })}</p>
            ) : (
              <>
                {stage === "edit" && (
                  <>
                    {scoped ? (
                      <>
                        <Field label={t("Teammate and device")}>
                          <Select
                            value={scoped.target}
                            options={(scoped.targets ?? []).map((d) => ({
                              value: d.key,
                              label: d.member + " · " + d.suffix,
                            }))}
                            onChange={(value) => {
                              setSelected(value);
                              refresh();
                            }}
                          />
                        </Field>
                        <p>{t("You can only lower the levels shown for this device.")}</p>
                      </>
                    ) : (
                      <p>
                        {t(
                          "Choose the most this person can do on any confirmed device. Saving fixes each device’s current access as its upper limit, even if a custom role later allows more.",
                        )}
                      </p>
                    )}
                    {labelledAgents(review.agents).map((a) => (
                      <Field key={a.id} label={a.name}>
                        <Select
                          value={limits[a.id]}
                          onChange={(level) => setLimits((prior) => ({ ...prior, [a.id]: level }))}
                          disabled={a.maximum === "none"}
                          options={options.filter(
                            (o) => strength.indexOf(o.value) <= strength.indexOf(a.maximum),
                          )}
                        />
                      </Field>
                    ))}
                    {scoped && !review.agents.some((a) => a.maximum !== "none") && (
                      <p>{t("There are no levels you can lower on this device.")}</p>
                    )}
                    {!scoped && !review.agents.length && <p>{t("There are no agents in this workspace.")}</p>}
                  </>
                )}
                {scoped && (
                  <p>
                    {t(
                      "The first device limit also hides future agents, blocks workspace files and caps access at today’s levels. Open work may stop.",
                    )}
                  </p>
                )}
                <TeamAgentImpact review={review} limits={limits} />
              </>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
