import { Command } from "cmdk";
import { useMemo, useState } from "react";
import type { Effect, PaletteTool, ToolField } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Popover, Select, Waiting } from "@/kit";
import { findTools } from "./add-step";
import { brief } from "./brief";
import { MailOutputSetup, mailOutput } from "./mail-output";
import type { Config } from "./model";
import { Part } from "./rows";
import { type SetupProps, wrong } from "./setup";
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
  const { step, names, set, problems } = props;
  const c = step.config as Config;
  const name = (c.tool as string) || "";
  const tool = useOp(
    "workflows.tool",
    { name },
    { enabled: Boolean(name), topics: ["connections", "mcp_servers"] },
  );
  const input = (c.input as Record<string, unknown>) ?? {};
  const email = mailOutput(name, input);
  const put = (field: string, v: unknown) => {
    const next = { ...input, [field]: v };
    if (v === undefined || v === "") delete next[field];
    set({ input: next }, `input.${field}`);
  };
  const [all, setAll] = useState(false);
  const fields = tool.data?.fields ?? [];
  const first = fields.filter(
    (f) => f.required || input[f.name] !== undefined || wrong(problems, `input.${f.name}`),
  );
  // A tool that asks for nothing still shows what it is mostly about.
  for (const f of fields) if (first.length < 3 && !first.includes(f)) first.push(f);
  const rest = fields.filter((f) => !first.includes(f));
  const shown = all || rest.length <= 3 ? [...first, ...rest] : first;
  const known = names.tools.get(name);
  return (
    <>
      <Part title={t("Tool")}>
        <ToolPick
          tools={names.palette?.tools ?? []}
          area={areas[step.kind]}
          value={known?.title ?? name}
          onPick={(x) => set({ tool: x.name, input: {} })}
        />
        {known && <p className="text-sm text-mute">{brief(known.about)}</p>}
        {tool.data && effects[tool.data.effect] && (
          <p className="text-sm text-fg2">{t(effects[tool.data.effect] as string)}</p>
        )}
        {wrong(problems, "tool") && <p className="text-sm text-fail">{wrong(problems, "tool")}</p>}
      </Part>
      {tool.error && <ErrorNote error={tool.error} />}
      {name && tool.isLoading && <Waiting rows={2} />}
      {email && <MailOutputSetup {...props} mode={email} input={input} />}
      {!email &&
        shown.map((f) => (
          <ToolInput
            key={`${name}.${f.name}`}
            field={f}
            value={input[f.name]}
            error={wrong(problems, `input.${f.name}`)}
            onChange={(v) => put(f.name, v)}
          />
        ))}
      {!email && shown.length < fields.length && (
        <Button kind="ghost" size="sm" className="-ml-2 self-start" onClick={() => setAll(true)}>
          {t("Show {n} more settings", { n: fields.length - shown.length })}
        </Button>
      )}
    </>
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
      placeholder={structured ? t("Choose a value, or write it out as JSON") : undefined}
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
      className="w-96 p-0!"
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
              <span className="block truncate">{x.title}</span>
              <span className="block truncate text-sm text-mute">{brief(x.about)}</span>
            </Command.Item>
          ))}
          <Command.Empty className="px-2 py-4 text-mute">{t("Nothing by that name.")}</Command.Empty>
        </Command.List>
      </Command>
    </Popover>
  );
}
