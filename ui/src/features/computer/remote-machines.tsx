import type { Output } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Load, Section, StateLabel, type StateWords } from "@/kit";
import { RecoveryControl, recoveryOps } from "./remote-machine-recovery";

const ops = [
  "computer.machine_list",
  "computer.machine_assign",
  "computer.machine_start",
  "computer.machine_stop",
] as const;
const states: StateWords = {
  queued: ["quiet", "Queued"],
  starting: ["working", "Starting"],
  running: ["done", "Running"],
  stopping: ["working", "Stopping"],
  stopped: ["quiet", "Stopped"],
};
type Inventory = Output<"computer.machine_list">;
type Machine = Inventory["machines"][number];

function diskPercent(machine: Machine) {
  const used = machine.disk_used_bytes;
  const free = machine.disk_free_bytes;
  if (used == null || free == null || used + free <= 0) return undefined;
  return Math.ceil((used / (used + free)) * 100);
}

export function RemoteMachines() {
  const supported = useHasAll(ops);
  const inventory = useOp(
    "computer.machine_list",
    {},
    {
      enabled: supported,
      topics: ["computer_machines"],
      every: 30_000,
    },
  );
  if (!supported) return null;
  return (
    <Section title={t("Remote computers")}>
      <Load query={inventory}>
        {(data) => <Controls data={data} refresh={() => void inventory.refetch()} />}
      </Load>
    </Section>
  );
}

function Controls({ data, refresh }: { data: Inventory; refresh: () => void }) {
  const { team, byId } = useAgents();
  const canRecover = useHasAll(recoveryOps);
  const assign = useAction("computer.machine_assign", { quiet: true, onSuccess: refresh });
  const start = useAction("computer.machine_start", { quiet: true, onSuccess: refresh });
  const stop = useAction("computer.machine_stop", { quiet: true, onSuccess: refresh });
  const pending = assign.isPending || start.isPending || stop.isPending;
  const error = assign.error || start.error || stop.error;
  const machines = new Map(data.machines.map((machine) => [machine.id, machine]));
  const assigned = new Map(
    data.assignments.map(({ agent_id, machine_id }) => [agent_id, machines.get(machine_id)]),
  );
  return (
    <div className="space-y-4">
      {!data.configured && (
        <p className="text-sm text-fg2">
          {t("Ask your engine administrator to connect a remote computer provider.")}
        </p>
      )}
      {error && <ErrorNote error={error} />}
      {(data.configured || data.machines.length > 0) && (
        <>
          <p className="text-sm text-fg2">
            {t(
              "A private computer belongs to one agent. Agents on the shared computer can work together in its shared folder. Switching keeps files on their original disks.",
            )}
          </p>
          <div className="divide-y divide-line">
            {team.map((agent) => (
              <label key={agent.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
                <span className="min-w-0 break-words">{agentName(agent, { always: true })}</span>
                <select
                  className="rounded-md border border-line bg-surface px-2 py-1 text-sm"
                  value={assigned.get(agent.id)?.scope ?? ""}
                  disabled={pending || (!data.configured && !assigned.has(agent.id))}
                  onChange={(event) => {
                    const value = event.target.value;
                    assign.mutate({
                      agent_id: agent.id,
                      scope: value === "private" || value === "shared" ? value : null,
                    });
                  }}
                >
                  <option value="">{t("No remote computer")}</option>
                  <option value="private" disabled={!data.configured}>
                    {t("Private computer")}
                  </option>
                  <option value="shared" disabled={!data.configured}>
                    {t("Shared computer")}
                  </option>
                </select>
              </label>
            ))}
          </div>
          {data.machines.map((machine) => {
            const percent = diskPercent(machine);
            const members = data.assignments.filter((assignment) => assignment.machine_id === machine.id);
            const canStart = members.some(({ agent_id }) => {
              const agent = byId.get(agent_id);
              return agent && agent.state !== "archived";
            });
            const names = members
              .map(({ agent_id }) => byId.get(agent_id))
              .filter((agent) => agent !== undefined);
            const name =
              machine.scope === "private"
                ? t("Private computer for {name}", {
                    name: agentName(byId.get(machine.agent_id ?? ""), { always: true }),
                  })
                : t("Shared computer");
            return (
              <div key={machine.id} className="space-y-2 rounded-lg border border-line p-3">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="flex-1 font-medium">{name}</span>
                  {machine.recovery_pending ? (
                    <span role="status" className="text-sm text-fg2">
                      {machine.error ? t("Recovery needs attention") : t("Recovering computer")}
                    </span>
                  ) : (
                    <StateLabel state={machine.state} words={states} />
                  )}
                  {machine.state === "stopped" && (
                    <Button
                      size="sm"
                      disabled={!data.configured || !canStart || pending}
                      onClick={() => start.mutate({ id: machine.id })}
                    >
                      {t("Start")}
                    </Button>
                  )}
                  {machine.state !== "stopped" &&
                    (machine.state !== "stopping" || machine.recovery_pending) && (
                      <Button size="sm" disabled={pending} onClick={() => stop.mutate({ id: machine.id })}>
                        {t("Stop")}
                      </Button>
                    )}
                  {canRecover && (
                    <RecoveryControl
                      id={machine.id}
                      name={name}
                      disabled={pending || machine.recovery_pending}
                      refresh={refresh}
                    />
                  )}
                </div>
                {machine.scope === "shared" && names.length > 0 && (
                  <p className="text-sm text-fg2">
                    {names.map((agent) => agentName(agent, { always: true })).join(", ")}
                  </p>
                )}
                <p className="text-sm text-fg2">
                  {percent == null
                    ? t("Files stay on the remote disk when the computer stops.")
                    : t("{percent}% of disk used", { percent })}
                </p>
                {machine.metering === "running" && (
                  <p className="text-sm text-fg2">
                    {t("This provider charges for compute while the computer runs.")}
                  </p>
                )}
                {machine.metering === "always" && (
                  <p className="text-sm text-fg2">
                    {t("This provider can charge while the computer is stopped.")}
                  </p>
                )}
                {machine.error && (
                  <p role="status" className="text-sm text-fail">
                    {said(machine.error)}
                  </p>
                )}
              </div>
            );
          })}
        </>
      )}
    </div>
  );
}
