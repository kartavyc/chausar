import type { ReactNode } from "react";
import type { OnlyIf, RoutineCheck, RoutinePreview } from "@/contracts";
import { useOp } from "@/engine";
import type { Names } from "@/features/workflows/names";
import { ToolInput, ToolPick } from "@/features/workflows/tool-setup";
import { t } from "@/i18n";
import { Field, Select, Switch } from "@/kit";
import { useOwner } from "@/shell/role";
import { CheckDates, pointer } from "./check-dates";
import { fileWatchOp, isFileWatch } from "./file-watch";
import { emptyWatch, eventWatch, McpEventPicker, useEventDiscovery } from "./mcp-event";
import { ScriptPicker } from "./script-picker";

export const checkType = (c: RoutineCheck) => (c.query as { type?: string } | null | undefined)?.type;

/** Looking first costs nothing: it is done by the engine, and an agent is only woken when it finds something. */
export function Look({
  schedule,
  check,
  onChange,
  names,
  canUseScript,
  offerFileWatch,
  fileWatchFields,
}: {
  schedule: RoutinePreview;
  check: RoutineCheck | null;
  onChange: (c: RoutineCheck | null) => void;
  names: Names;
  canUseScript: boolean;
  offerFileWatch: boolean;
  fileWatchFields: ReactNode;
}) {
  const types = useOp("objects.types", {});
  const op = check?.op ?? "";
  const watchesFiles = isFileWatch(check);
  const tool = useOp("workflows.tool", { name: op }, { enabled: !!op && !watchesFiles });
  const event = eventWatch(check);
  const script = check?.script;
  const canDiscover = useEventDiscovery();
  const owner = useOwner();
  const other = !!check && !event && !script && !watchesFiles && !check.query;
  return (
    <div className="flex flex-col gap-3">
      <Switch
        checked={check !== null}
        onChange={(on) => onChange(on ? { query: { type: "" }, only_if: "changed" } : null)}
        label={t("Look first, and only go on if there is something")}
        hint={
          script
            ? t("The script decides whether the routine starts at each scheduled time.")
            : event
              ? t("The routine checks for events at the scheduled times.")
              : watchesFiles
                ? t(
                    "The first scheduled check records what is there. Later checks start the routine when something changes.",
                  )
                : t("Looking is free. No AI is used unless it finds something.")
        }
      />
      {check && (
        <div className="flex flex-col gap-3 border-l border-line pl-4">
          <Field label={t("Look at")}>
            <Select
              value={
                watchesFiles
                  ? ":files"
                  : script
                    ? ":script"
                    : event
                      ? "mcp_event"
                      : other
                        ? "other"
                        : (checkType(check) ?? "")
              }
              placeholder={t("Choose")}
              onChange={(v) =>
                onChange(
                  v === "mcp_event"
                    ? { mcp_event: emptyWatch(), only_if: "changed" }
                    : v === ":script"
                      ? { script: { path: "" }, only_if: "changed" }
                      : v === ":files"
                        ? { op: fileWatchOp, only_if: "changed" }
                        : v === "other"
                          ? { op: "", input: {}, only_if: check.only_if }
                          : { query: { type: v }, only_if: check.only_if },
                )
              }
              options={[
                ...(types.data ?? []).map((x) => ({ value: x.name, label: x.plural || x.title })),
                { value: "other", label: t("Something else") },
                ...(offerFileWatch || watchesFiles
                  ? [{ value: ":files", label: t("Files or folders") }]
                  : []),
                ...((canDiscover && owner) || event ? [{ value: "mcp_event", label: t("MCP events") }] : []),
                ...(canUseScript || script ? [{ value: ":script", label: t("Check script") }] : []),
              ]}
            />
          </Field>
          {script && (
            <ScriptPicker path={script.path} onChange={(path) => onChange({ ...check, script: { path } })} />
          )}
          {event && (
            <McpEventPicker
              watch={event}
              change={(mcp_event) => onChange({ mcp_event, only_if: "changed" })}
            />
          )}
          {fileWatchFields}
          {other && (
            <>
              <ToolPick
                tools={(names.palette?.tools ?? []).filter(
                  (x) => x.name !== fileWatchOp && (x.effect === "read" || x.effect === "fetch"),
                )}
                value={names.tool(op) ?? op}
                onPick={(x) => onChange({ op: x.name, input: {}, only_if: check.only_if })}
              />
              {tool.data?.fields
                .filter(
                  (f) =>
                    (f.required || check.input?.[f.name] !== undefined || /list|group/.test(f.type)) &&
                    !check.relative_dates?.includes(pointer(f.name)),
                )
                .map((f) =>
                  check.relative_dates?.some((path) => path.startsWith(pointer(f.name) + "/")) ? (
                    <div key={f.name} className="space-y-1">
                      <p className="font-medium">{f.label}</p>
                      <pre className="text-sm whitespace-pre-wrap wrap-anywhere">
                        {JSON.stringify(check.input?.[f.name], null, 2)}
                      </pre>
                    </div>
                  ) : (
                    <ToolInput
                      key={`${op}.${f.name}`}
                      field={f}
                      value={check.input?.[f.name]}
                      onChange={(v) => onChange({ ...check, input: { ...check.input, [f.name]: v } })}
                    />
                  ),
                )}
            </>
          )}
          {!event && !script && !watchesFiles && (
            <>
              <CheckDates
                check={check}
                schedule={schedule}
                fields={tool.data?.fields ?? []}
                type={types.data?.find((x) => x.name === checkType(check))}
                onChange={onChange}
              />
              <Field label={t("Go on if")}>
                <Select<OnlyIf>
                  value={check.only_if ?? "changed"}
                  onChange={(only_if) => onChange({ ...check, only_if })}
                  options={[
                    { value: "changed", label: t("It is different from last time") },
                    { value: "not_empty", label: t("There is anything at all") },
                    ...(check.where?.length
                      ? [{ value: "matches" as const, label: t("It matches what was set up") }]
                      : []),
                  ]}
                />
              </Field>
            </>
          )}
        </div>
      )}
    </div>
  );
}
