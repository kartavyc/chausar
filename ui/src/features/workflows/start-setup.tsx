import { HookFilters } from "./hook-filters";
import { useState } from "react";
import type { HookFilter, FieldMatch, WorkflowSchedule } from "@/contracts";
import { useAction, useCurrentServer, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Choices, CopyButton, Field, Select } from "@/kit";
import { MessageStart } from "./message-start";
import type { Config, Step } from "./model";
import { FieldsEditor, Part, Rules } from "./rows";
import { ScheduleEditor } from "./schedule";
import { EventPick, type SetupProps, wrong } from "./setup";

/** What sets the workflow off. */
export function StartSetup({ step, def, workflow, names, set, change, problems }: SetupProps) {
  const c = step.config as Config;
  const on = (c.on as string) ?? "manual";
  const become = (next: string) => {
    const fresh: Record<string, Config> = {
      manual: {},
      schedule: { schedule: { cron: "0 9 * * 1-5" }, skip_if_running: true },
      webhook: { check: "secret" },
      object: { type: "", change: ["created"] },
      message: {},
      event: { topic: "outreach", event: "replied" },
    };
    const gone = Object.fromEntries(Object.keys(c).map((k) => [k, undefined]));
    set({ ...gone, on: next, ...fresh[next] });
  };
  return (
    <>
      <Choices
        label={t("What sets it off")}
        value={on}
        onChange={become}
        options={[
          { value: "manual", label: t("You, by pressing run") },
          { value: "schedule", label: t("A time") },
          { value: "message", label: t("A message coming in") },
          { value: "object", label: t("A record being added or changed") },
          { value: "webhook", label: t("Another service calling a web address") },
          { value: "event", label: t("Anything else that happens in Chausar") },
        ]}
      />
      {on === "manual" && (
        <Part title={t("Ask for")} hint={t("A short form shown before it runs.")}>
          <FieldsEditor
            fields={def.inputs ?? []}
            onChange={(inputs) => change((d) => ({ ...d, inputs }), "inputs")}
          />
        </Part>
      )}
      {on === "schedule" && (
        <>
          <ScheduleEditor
            value={(c.schedule as WorkflowSchedule) ?? {}}
            onChange={(schedule) => set({ schedule }, "schedule")}
          />
          <Field label={t("If Chausar was not running at that time")}>
            <Select
              value={(c.catch_up as string) ?? "once"}
              onChange={(v) => set({ catch_up: v === "once" ? undefined : v })}
              options={[
                { value: "once", label: t("Run once when it is back") },
                { value: "skip", label: t("Wait for the next time") },
                { value: "each", label: t("Make up for each missed time") },
              ]}
            />
          </Field>
          <div className="flex flex-col gap-1.5">
            <Checkbox
              checked={c.skip_if_running === true}
              label={t("Skip if an earlier run is still open")}
              onChange={(v) => set({ skip_if_running: v || undefined })}
            />
            <p className="text-sm text-mute">
              {t("Includes work waiting in line or for an answer. See skipped times in Runs.")}
            </p>
          </div>
        </>
      )}
      {on === "webhook" && (
        <HookSetup key={workflow + ":" + step.id} step={step} workflow={workflow} set={set} />
      )}
      {on === "object" && <ObjectStart config={c} set={set} error={wrong(problems, "type")} />}
      {on === "message" && <MessageStart config={c} set={set} />}
      {on === "event" && (
        <>
          <EventPick
            names={names}
            topic={(c.topic as string) ?? ""}
            event={c.event as string | undefined}
            onChange={(x) => set(x, "event")}
          />
          <Where config={c} set={set} />
        </>
      )}
    </>
  );
}

function Where({ config: c, set }: { config: Config; set: SetupProps["set"] }) {
  const where = (c.where as FieldMatch[]) ?? [];
  return (
    <Part
      title={t("Only when")}
      hint={where.length ? t("All of these must hold. Name the field, such as fields.status.") : undefined}
    >
      <Rules
        what={t("Field")}
        rules={where.map((w) => ({ value: w.field, op: w.op, to: w.value }))}
        onChange={(r) =>
          set(
            {
              where: r.length
                ? r.map((x) => ({ field: String(x.value ?? ""), op: x.op, value: x.to }))
                : undefined,
            },
            "where",
          )
        }
      />
    </Part>
  );
}

function ObjectStart({ config: c, set, error }: { config: Config; set: SetupProps["set"]; error?: string }) {
  const types = useOp("objects.types", {});
  const change = (c.change as string[]) ?? ["created"];
  const ways: [string, string][] = [
    ["created", t("It is added")],
    ["updated", t("It is changed")],
    ["state", t("Its stage changes")],
    ["archived", t("It is put away")],
  ];
  return (
    <>
      <Field label={t("Kind of record")} error={error}>
        <Select
          value={(c.type as string) ?? ""}
          onChange={(type) => set({ type })}
          options={(types.data ?? []).map((x) => ({ value: x.name, label: x.title || x.name }))}
        />
      </Field>
      <Part title={t("When")}>
        {ways.map(([id, label]) => (
          <Checkbox
            key={id}
            label={label}
            checked={change.includes(id)}
            onChange={(on) => {
              const next = on ? [...change, id] : change.filter((x) => x !== id);
              if (next.length) set({ change: next });
            }}
          />
        ))}
      </Part>
      <Where config={c} set={set} />
    </>
  );
}

/** The address another service calls, and how it proves that it may. */
function HookSetup({ step, workflow, set }: { step: Step; workflow: string; set: SetupProps["set"] }) {
  const c = step.config as Config;
  const server = useCurrentServer();
  const open = useAction("workflows.hook_secret");
  const [secret, setSecret] = useState<{ path: string; secret: string } | null>(null);
  const address = secret && new URL(secret.path, server.url || window.location.origin).toString();
  const show = (renew = false) =>
    open.mutate({ workflow_id: workflow, node_id: step.id, renew }, { onSuccess: setSecret });
  return (
    <>
      <Field label={t("How the caller proves who it is")}>
        <Select
          value={(c.check as string) ?? "secret"}
          onChange={(check) => set({ check })}
          options={[
            { value: "secret", label: t("Sends the secret"), hint: t("In the Authorization header") },
            { value: "signature", label: t("Signs each call"), hint: t("The way Stripe does") },
            {
              value: "body_signature",
              label: t("Signs the content"),
              hint: t("The way GitHub and many others do"),
            },
          ]}
        />
      </Field>
      <HookFilters
        rules={(c.only as HookFilter[]) ?? []}
        change={(only) => set({ only: only.length ? only : undefined }, "only")}
      />
      {secret && address ? (
        <Part title={t("Give these to the other service")}>
          <Shown label={t("Address")} value={address} />
          <Shown label={t("Secret")} value={secret.secret} />
          <Button size="sm" className="self-start" busy={open.isPending} onClick={() => show(true)}>
            {t("Make a new secret")}
          </Button>
        </Part>
      ) : (
        <Button className="self-start" busy={open.isPending} onClick={() => show()}>
          {t("Show the address and secret")}
        </Button>
      )}
      <p className="text-sm text-mute">{t("It starts listening when the workflow goes live.")}</p>
    </>
  );
}
const Shown = ({ label, value }: { label: string; value: string }) => (
  <div className="flex items-center gap-1 rounded-md border border-line bg-inner py-1 pl-2.5 pr-1">
    <span className="min-w-0 flex-1">
      <span className="block text-sm text-mute">{label}</span>
      <span className="block truncate font-mono text-sm" title={value}>
        {value}
      </span>
    </span>
    <CopyButton text={value} label={t("Copy {name}", { name: label.toLowerCase() })} />
  </div>
);
