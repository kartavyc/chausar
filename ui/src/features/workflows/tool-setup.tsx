import { Command } from "cmdk";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Effect, PaletteTool, ToolField } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Popover, Select, Waiting } from "@/kit";
import { MediaCost } from "../workflow-media/cost";
import { makesMedia } from "../workflow-media/fields";
import { mediaTool } from "../workflow-media/orders";
import { findTools } from "./add-step";
import { toolSummary, toolTitle } from "./brief";
import { MailOutputSetup, mailOutput } from "./mail-output";
import type { Config } from "./model";
import { Part } from "./rows";
import type { SetupProps } from "./setup";
import { useToolFields } from "./tool-fields";
import { closestInput, inputObject, inputProblems, toolInputFields } from "./tool-input-shape";
import { toolProblem } from "./tool-input-words";
import { ToolIssues, type ToolDrafts, TypedToolInput } from "./typed-tool-input";
import { ValueField } from "./values";

const areas: Record<string, string> = { browser: "browser", computer: "computer", media: "content" };
/** What a tool may do to the world, when that is worth knowing before it is used. */
const effects: Partial<Record<Effect, string>> = {
  send: "This sends something to someone. You are asked first, unless you allowed it.",
  publish: "This makes something public. You are asked first, unless you allowed it.",
  spend: "This spends money. You are always asked first.",
  delete: "This removes something. You are asked first, unless you allowed it.",
  admin: "This changes how Chausar is set up. You are always asked first.",
};

export function ToolSetup(props: SetupProps) {
  const { step, names, set, problems, problemFocus, toolDrafts } = props;
  const c = step.config as Config;
  const name = (c.tool as string) || "";
  const tool = useOp(
    "workflows.tool",
    { name },
    { enabled: Boolean(name), topics: ["connections", "mcp_servers"] },
  );
  const whole = c.input !== undefined && !inputObject(c.input);
  const input = inputObject(c.input) ?? {};
  const email = mailOutput(name, input);
  const put = (field: string, v: unknown, path: string) => {
    const next = { ...input, [field]: v };
    if (v === undefined) delete next[field];
    set({ input: next }, path);
  };
  const [all, setAll] = useState(false);
  const bucket = JSON.stringify([step.id, name]);
  const drafts = toolDrafts.get(bucket) ?? (new Map() as ToolDrafts);
  if (!toolDrafts.has(bucket)) toolDrafts.set(bucket, drafts);
  const priced = name === "content.generate" || name === "content.transcribe";
  // Use the same fixed settings for available choices as for the price, but edit the original expressions.
  const resolved = priced && inputObject(mediaTool(name, input, props.def.settings?.values)?.input);
  const fields = useToolFields(
    name,
    toolInputFields(tool.data?.input_schema, tool.data?.fields ?? [], input),
    resolved || input,
  );
  const paths = email
    ? email === "reply"
      ? ["input.thread_id", "input.reply_to_message_id", "input.route", "input.subject", "input.text"]
      : ["input.from", "input.to", "input.subject", "input.text"]
    : fields.map((f) => `input.${f.name}`);
  const { byPath, rest } = inputProblems(problems.filter(toolProblem), ["tool", ...paths]);
  const aimed = problemFocus?.field ? closestInput(problemFocus.field, paths) : undefined;
  const drafted = new Set([...drafts.keys()].map((path) => closestInput(path, paths)));
  const first = fields.filter((f) => {
    const path = `input.${f.name}`;
    return (
      (priced && f.name === "confirm_cost") ||
      (makesMedia(name) && f.name === "provider") ||
      (name === "content.transcribe" && f.name === "engine") ||
      f.required ||
      Object.hasOwn(input, f.name) ||
      byPath.has(path) ||
      drafted.has(path) ||
      path === aimed
    );
  });
  // A tool that asks for nothing still shows what it is mostly about.
  for (const f of fields) if (first.length < 3 && !first.includes(f)) first.push(f);
  const extra = fields.filter((f) => !first.includes(f));
  const technical = extra.filter(
    (f) => makesMedia(name) && ["order_key", "expected_quote", "confirm_cost"].includes(f.name),
  );
  const optional = extra.filter((f) => !technical.includes(f));
  const [advanced, setAdvanced] = useState(false);
  const shown = [...first, ...(all || optional.length <= 3 ? optional : []), ...(advanced ? technical : [])];
  const known = names.tools.get(name);
  const form = useRef<HTMLDivElement>(null);
  const waiting = Boolean(name && tool.isLoading);
  useEffect(() => {
    if (!problemFocus?.field || waiting) return;
    const requested = problemFocus.field;
    const frame = requestAnimationFrame(() => {
      const inputs = [...(form.current?.querySelectorAll<HTMLElement>("[data-workflow-input]") ?? [])];
      const path = closestInput(
        requested,
        inputs.map((el) => el.dataset.workflowInput ?? ""),
      );
      const target = inputs.find((el) => el.dataset.workflowInput === path);
      const control = target?.querySelector<HTMLElement>("[role=textbox], [role=combobox], textarea, input");
      (control?.closest("[data-workflow-input]") === target ? control : target)?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [problemFocus, waiting]);
  return (
    <div ref={form} className="flex min-w-0 flex-col gap-5">
      <div data-workflow-input="tool" tabIndex={-1}>
        <Part title={t("Tool")}>
          <ToolPick
            tools={names.palette?.tools ?? []}
            area={areas[step.kind]}
            value={known ? toolTitle(known) : name}
            onPick={(x) => {
              if (x.name !== name) set({ tool: x.name, input: {} });
            }}
          />
          {known && <p className="text-sm text-mute">{toolSummary(known)}</p>}
          {tool.data && effects[tool.data.effect] && (
            <p className="text-sm text-fg2">{t(effects[tool.data.effect] as string)}</p>
          )}
          <ToolIssues issues={byPath.get("tool") ?? []} at="tool" />
        </Part>
      </div>
      {tool.error && <ErrorNote error={tool.error} />}
      {whole ? (
        <TypedToolInput
          root={tool.data?.input_schema}
          path="input"
          field={{ name: "input", label: t("Step inputs"), required: false, schema: true }}
          value={c.input}
          problems={problems.filter((p) => p.field?.startsWith("input"))}
          drafts={drafts}
          onChange={(value) => set({ input: value === undefined ? {} : value }, "input")}
        />
      ) : (
        <div data-workflow-input="input" tabIndex={-1} className="flex min-w-0 flex-col gap-4">
          <ToolIssues issues={rest} at="input" />
          {waiting && <Waiting rows={2} />}
          {email && <MailOutputSetup {...props} mode={email} input={input} issues={byPath} />}
          {!email &&
            !waiting &&
            shown.map((f) => (
              <TypedToolInput
                key={f.name}
                root={tool.data?.input_schema}
                field={f}
                path={`input.${f.name}`}
                value={Object.hasOwn(input, f.name) ? input[f.name] : undefined}
                problems={byPath.get(`input.${f.name}`) ?? []}
                drafts={drafts}
                onChange={(v, path) => put(f.name, v, path)}
              />
            ))}
          {!email && !all && optional.length > 3 && (
            <Button kind="ghost" size="sm" className="-ml-2 self-start" onClick={() => setAll(true)}>
              {t("Show {n} more settings", { n: optional.length })}
            </Button>
          )}
          {!email && (all || optional.length <= 3) && !advanced && technical.length > 0 && (
            <Button kind="ghost" size="sm" className="-ml-2 self-start" onClick={() => setAdvanced(true)}>
              {t("Advanced order settings")}
            </Button>
          )}
        </div>
      )}
      <MediaCost settings={props.def.settings} tool={name} input={c.input} />
    </div>
  );
}

const LONG = /^(body|text|prompt|instructions|description|content|note|message|html|markdown|outcome)$/;
const VALUE = "use:value";
export function ToolInput({
  field: f,
  value,
  error,
  onChange,
}: {
  field: ToolField;
  value: unknown;
  error?: string;
  onChange: (v: unknown) => void;
}) {
  const yesNo = f.type === "yes or no";
  const picks = yesNo
    ? [
        { value: "true", label: t("Yes") },
        { value: "false", label: t("No") },
      ]
    : f.options.map((o) => {
        const s = o.replaceAll("_", " ");
        return { value: o, label: s.charAt(0).toUpperCase() + s.slice(1) };
      });
  const held = typeof value === "string" && value.includes("{{");
  const [own, setOwn] = useState(held);
  const about = f.about ?? undefined;
  if (picks.length && !own)
    return (
      <Field label={f.label} optional={!f.required} hint={about} error={error}>
        <Select
          value={value === undefined ? "" : String(value)}
          placeholder={t("Not set")}
          onChange={(v) => {
            if (v === VALUE) {
              setOwn(true);
              onChange(undefined);
            } else onChange(v === "unset" ? undefined : yesNo ? v === "true" : v);
          }}
          options={[
            ...(f.required || value === undefined ? [] : [{ value: "unset", label: t("Not set") }]),
            ...picks,
            { value: VALUE, label: t("A value from an earlier step") },
          ]}
        />
      </Field>
    );
  const structured = /list|group/.test(f.type);
  return (
    <ValueField
      label={f.label}
      optional={!f.required}
      hint={about}
      error={error}
      long={LONG.test(f.name)}
      placeholder={structured ? t("Insert a value from an earlier step") : undefined}
      value={value}
      onChange={onChange}
      onDone={(text) => {
        // A list written out becomes a real list once the field is left.
        if (!structured || !/^\s*[[{](?!\{)/.test(text)) return;
        try {
          onChange(JSON.parse(text));
        } catch {
          // Left as it was typed; the engine says what is wrong with it.
        }
      }}
    />
  );
}

export function ToolPick({
  tools,
  area,
  value,
  onPick,
}: {
  tools: PaletteTool[];
  area?: string;
  value: string;
  onPick: (x: PaletteTool) => void;
}) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const here = useMemo(() => (area ? tools.filter((x) => x.area === area) : tools), [tools, area]);
  const found = text.trim() ? findTools(here, text, 40) : here.slice(0, 60);
  return (
    <Popover
      open={open}
      onOpenChange={setOpen}
      label={t("Choose a tool")}
      className="w-96 max-w-[calc(100vw-1rem)] p-0!"
      trigger={
        <Button className="w-full justify-start!">
          <span className="truncate">{value || t("Choose a tool")}</span>
        </Button>
      }
    >
      <Command shouldFilter={false} loop label={t("Choose a tool")}>
        <Command.Input
          autoFocus
          value={text}
          onValueChange={setText}
          placeholder={t("What should it do?")}
          className="h-10 w-full border-b border-line bg-transparent px-3 outline-none touch:text-[16px]"
        />
        <Command.List className="max-h-80 overflow-y-auto p-1">
          {found.map((x) => (
            <Command.Item
              key={x.name}
              value={x.name}
              onSelect={() => {
                onPick(x);
                setOpen(false);
                setText("");
              }}
              className="rounded-sm px-2 py-1.5 data-[selected=true]:bg-hover"
            >
              <span className="block truncate">{toolTitle(x)}</span>
              <span className="block truncate text-sm text-mute">{toolSummary(x)}</span>
            </Command.Item>
          ))}
          <Command.Empty className="px-2 py-4 text-mute">{t("Nothing by that name.")}</Command.Empty>
        </Command.List>
      </Command>
    </Popover>
  );
}
