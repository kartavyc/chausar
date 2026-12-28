import { useEffect, useRef, useState } from "react";
import type { Inventory, SupervisedBrowserProfile, SupervisedSiteAssignment } from "@/contracts";
import { asError, useCall, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load, Select } from "@/kit";

const operations = [
  "computer.machine_list",
  "browser.supervised_profiles",
  "browser.supervised_assignments",
  "browser.supervised_open",
] as const;

type Props = {
  profile: SupervisedBrowserProfile;
  grant: SupervisedSiteAssignment;
  agent: string;
  refresh: () => void;
};

type Machine = Inventory["machines"][number];

function assignedMachines(data: Inventory, workspace: string, agent: string) {
  return data.machines.filter(
    (machine) =>
      machine.workspace_id === workspace &&
      (machine.scope === "shared" || machine.agent_id === agent) &&
      data.assignments.some((entry) => entry.machine_id === machine.id && entry.agent_id === agent),
  );
}

function ready(machine: Machine) {
  return !machine.recovery_pending && (machine.state === "stopped" || machine.state === "running");
}

function revision(machine: Machine) {
  return JSON.stringify([
    machine.id,
    machine.created_at,
    machine.updated_at,
    machine.state,
    machine.running_since,
  ]);
}

// The supervised profiles editor already requires the direct host owner.
export function BrowserRecovery(props: Props) {
  const server = useCurrentServer();
  const local = window.__CHAUSAR__;
  if (local?.platform !== "desktop" || local.url !== server.url) return null;
  return <RecoveryControl {...props} />;
}

function RecoveryControl(props: Props) {
  const available = useHasAll(operations);
  const [open, setOpen] = useState(false);
  if (!available) return null;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Recover browser access after replacing a host")}
      </Button>
      {open && <RecoveryDialog {...props} close={() => setOpen(false)} />}
    </>
  );
}

function RecoveryDialog({ profile, grant, agent, refresh, close }: Props & { close: () => void }) {
  const { id: workspace } = useWorkspace();
  const inventory = useOp("computer.machine_list", {}, { topics: ["computer_machines"] });
  const call = useCall();
  const request = useRef<AbortController | null>(null);
  const [choice, setChoice] = useState<string>();
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<ReturnType<typeof asError> | null>(null);
  const [result, setResult] = useState<"active" | "opened" | "changed">();
  useEffect(() => () => request.current?.abort(), []);

  const machines = inventory.data ? assignedMachines(inventory.data, workspace, grant.agent_id) : [];
  const eligible = machines.filter(ready);
  const selected = eligible.find((machine) => revision(machine) === choice);

  async function openSite() {
    if (!selected || inventory.error || profile.open || request.current || result === "opened") return;
    const controller = new AbortController();
    const { signal } = controller;
    request.current = controller;
    setPending(true);
    setProblem(null);
    setResult(undefined);
    try {
      const [current, profiles, assignments] = await Promise.all([
        call("computer.machine_list", {}, signal),
        call("browser.supervised_profiles", {}, signal),
        call("browser.supervised_assignments", { profile: profile.id }, signal),
      ]);
      if (signal.aborted) return;
      const sameMachine = assignedMachines(current, workspace, grant.agent_id).some(
        (machine) => ready(machine) && revision(machine) === choice,
      );
      const sameSite = assignments.some(
        (site) => site.id === grant.id && site.origin === grant.origin && site.agent_id === grant.agent_id,
      );
      const currentProfile = profiles.find((item) => item.id === profile.id && item.name === profile.name);
      if (!sameMachine || !sameSite || !currentProfile) {
        setResult("changed");
        setChoice(undefined);
        void inventory.refetch();
        return;
      }
      if (currentProfile.open) {
        setResult("active");
        refresh();
        return;
      }
      // The operation checks the host owner, active workspace, exact assignment and open window again.
      await call("browser.supervised_open", { profile: profile.id, assignment: grant.id }, signal);
      if (signal.aborted) return;
      setResult("opened");
      refresh();
    } catch (error) {
      if (!signal.aborted) setProblem(asError(error));
    } finally {
      if (!signal.aborted) setPending(false);
      request.current = null;
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(next) => !next && !pending && close()}
      title={t("Recover browser access")}
      about={t("Choose an existing computer assigned to {agent} in this workspace.", { agent })}
      actions={
        <>
          <Button disabled={pending} onClick={close}>
            {t("Close")}
          </Button>
          {result !== "opened" && (
            <Button
              kind="primary"
              busy={pending}
              disabled={!selected || !!inventory.error || profile.open || result === "active"}
              onClick={openSite}
            >
              {t("Open site to sign in")}
            </Button>
          )}
        </>
      }
    >
      <div className="grid gap-3 text-sm">
        <p className="text-fg2">
          {t(
            "The site opens in a supervised browser on this desktop. If the site asks, sign in yourself. Browser sign-ins stay on the computer where you entered them.",
          )}
        </p>
        <p className="break-all">
          <bdi>{profile.name}</bdi> · <bdi dir="ltr">{grant.origin}</bdi>
        </p>
        <Load query={inventory}>
          {() =>
            eligible.length ? (
              <Select
                label={t("Existing computer")}
                value={selected ? choice : undefined}
                onChange={(value) => {
                  setChoice(value);
                  setResult(undefined);
                  setProblem(null);
                }}
                disabled={pending || result === "opened"}
                options={eligible.map((machine) => ({
                  value: revision(machine),
                  label:
                    machine.scope === "shared"
                      ? t("Shared computer")
                      : t("Private computer for {name}", { name: agent }),
                }))}
              />
            ) : (
              <p className="text-fg2">
                {machines.length
                  ? t("Wait for the computer to finish starting, stopping or recovering.")
                  : t("This agent has no existing computer assignment in this workspace.")}
              </p>
            )
          }
        </Load>
        {problem && <ErrorNote error={problem} />}
        {(result === "changed" || (choice && !selected && result !== "opened")) && (
          <p role="alert">
            {t("The computer, profile or site assignment changed. Check your selection again.")}
          </p>
        )}
        {result === "opened" ? (
          <p role="status">{t("The managed window is open. Check the site and sign in there if needed.")}</p>
        ) : (
          (profile.open || result === "active") && (
            <p role="status">{t("This profile already has a window open. Check the site in that window.")}</p>
          )
        )}
      </div>
    </Dialog>
  );
}
