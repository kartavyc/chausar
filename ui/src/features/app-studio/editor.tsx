/**
 * Declarative editor for App Studio blueprints: structured controls, optional validated JSON
 * editor, and a local safety & secret scan.
 */
import { ArrowDown, ArrowUp, Plus, ShieldAlert, ShieldCheck, Trash2 } from "lucide-react";
import { useState } from "react";
import { t, tn } from "@/i18n";
import { Button, Field, IconButton, Input, Section, Segmented, Select, Tag, Textarea } from "@/kit";
import {
  type AppAccent,
  type AppBlock,
  type AppBlueprint,
  MAX_BLOCKS,
  parseAppBlueprint,
  scanBlueprintSafety,
  serializeBlueprint,
} from "./model";

type EditorMode = "controls" | "json";
type AddBlockKind = "counter" | "toggle" | "text_input" | "note" | "metric";

const ACCENT_OPTIONS: { value: AppAccent; label: () => string }[] = [
  { value: "jade", label: () => t("Jade") },
  { value: "ink", label: () => t("Ink") },
  { value: "amber", label: () => t("Amber") },
  { value: "slate", label: () => t("Slate") },
];

export function BlueprintEditor({
  blueprint,
  readOnly,
  onChange,
  raw,
  onRaw,
}: {
  raw: string | null;
  onRaw: (raw: string | null) => void;
  blueprint: AppBlueprint;
  readOnly?: boolean;
  onChange: (next: AppBlueprint) => void;
}) {
  const mode: EditorMode = raw === null ? "controls" : "json";
  const parsed = raw === null ? null : parseAppBlueprint(raw);
  const [addKind, setAddKind] = useState<AddBlockKind>("counter");

  const findings = scanBlueprintSafety(blueprint);

  const switchMode = (next: EditorMode) => {
    if (next === mode || (parsed && !parsed.ok)) return;
    onRaw(next === "json" ? serializeBlueprint(blueprint) : null);
  };

  const updateBlock = (index: number, patch: Partial<AppBlock>) => {
    const blocks = blueprint.blocks.map((b, i) => (i === index ? ({ ...b, ...patch } as AppBlock) : b));
    onChange({ ...blueprint, blocks });
  };

  const moveBlock = (index: number, dir: -1 | 1) => {
    const target = index + dir;
    if (target < 0 || target >= blueprint.blocks.length) return;
    const blocks = [...blueprint.blocks];
    const [picked] = blocks.splice(index, 1);
    blocks.splice(target, 0, picked!);
    onChange({ ...blueprint, blocks });
  };

  const removeBlock = (index: number) => {
    const blocks = blueprint.blocks.filter((_, i) => i !== index);
    onChange({ ...blueprint, blocks });
  };

  const addBlock = () => {
    if (blueprint.blocks.length >= MAX_BLOCKS) return;
    let n = blueprint.blocks.length + 1;
    // A deleted or moved field leaves holes. Never reuse a surviving control or its state.
    while (
      Object.hasOwn(blueprint.initialState, `field_${n}`) ||
      blueprint.blocks.some((b) => b.id.endsWith(`_${n}`) || ("stateKey" in b && b.stateKey === `field_${n}`))
    )
      n++;
    const key = `field_${n}`;
    let block: AppBlock;
    const initialState = { ...blueprint.initialState };
    switch (addKind) {
      case "counter":
        initialState[key] = 0;
        block = {
          id: `counter_${n}`,
          type: "counter",
          label: t("New counter"),
          stateKey: key,
          step: 1,
          min: 0,
        };
        break;
      case "toggle":
        initialState[key] = false;
        block = { id: `toggle_${n}`, type: "toggle", label: t("New option"), stateKey: key };
        break;
      case "text_input":
        initialState[key] = "";
        block = { id: `input_${n}`, type: "text_input", label: t("New text field"), stateKey: key };
        break;
      case "metric": {
        const firstKey = Object.keys(blueprint.initialState)[0] ?? key;
        if (!(firstKey in initialState)) initialState[firstKey] = 0;
        block = {
          id: `metric_${n}`,
          type: "metric",
          label: t("New metric"),
          stateKey: firstKey,
          aggregation: "value",
        };
        break;
      }
      case "note":
        block = { id: `note_${n}`, type: "note", label: t("Note"), text: t("Local note text") };
        break;
    }
    onChange({ ...blueprint, initialState, blocks: [...blueprint.blocks, block] });
  };

  const applyJson = (text: string) => {
    onRaw(text);
    const next = parseAppBlueprint(text);
    onChange(next.ok ? next.blueprint : blueprint);
  };

  return (
    <div className="flex flex-col gap-6 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Segmented
          label={t("Editor mode")}
          value={mode}
          onChange={switchMode}
          options={[
            { value: "controls", label: t("Controls") },
            { value: "json", label: t("Blueprint JSON") },
          ]}
        />
        <Tag>{tn(blueprint.blocks.length, "1 block", "{n} blocks")}</Tag>
      </div>

      {mode === "json" ? (
        <div className="space-y-3">
          <Field
            label={t("Declarative blueprint JSON")}
            hint={t("Pure data only. Scripts, HTML tags and remote code are never run.")}
            error={parsed && !parsed.ok ? t(parsed.error) : undefined}
          >
            <Textarea
              className="font-mono text-xs"
              maxRows={22}
              value={raw ?? ""}
              disabled={readOnly}
              onChange={(e) => applyJson(e.target.value)}
            />
          </Field>
          {parsed && !parsed.ok && (
            <Button disabled={readOnly} onClick={() => onRaw(serializeBlueprint(blueprint))}>
              {t("Return to last valid JSON")}
            </Button>
          )}
        </div>
      ) : (
        <>
          <Section title={t("App details")} className="mb-0">
            <div className="flex flex-col gap-3">
              <Field label={t("App title")}>
                <Input
                  value={blueprint.title}
                  disabled={readOnly}
                  onChange={(e) => onChange({ ...blueprint, title: e.target.value })}
                />
              </Field>
              <Field label={t("Subtitle")} optional>
                <Input
                  value={blueprint.subtitle}
                  disabled={readOnly}
                  onChange={(e) => onChange({ ...blueprint, subtitle: e.target.value })}
                />
              </Field>
              <Field label={t("Accent")}>
                <Select
                  value={blueprint.accent}
                  disabled={readOnly}
                  onChange={(v) => onChange({ ...blueprint, accent: v })}
                  options={ACCENT_OPTIONS.map((o) => ({ value: o.value, label: o.label() }))}
                />
              </Field>
            </div>
          </Section>

          <Section
            title={t("Blocks")}
            className="mb-0"
            aside={
              !readOnly && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <Select
                    label={t("Block type to add")}
                    value={addKind}
                    onChange={setAddKind}
                    quiet
                    options={[
                      { value: "counter", label: t("Counter") },
                      { value: "toggle", label: t("Toggle") },
                      { value: "text_input", label: t("Text field") },
                      { value: "metric", label: t("Metric") },
                      { value: "note", label: t("Note") },
                    ]}
                  />
                  <Button
                    size="sm"
                    icon={Plus}
                    why={blueprint.blocks.length >= MAX_BLOCKS ? t("An app can have up to 40 blocks.") : null}
                    onClick={addBlock}
                  >
                    {t("Add block")}
                  </Button>
                </div>
              )
            }
          >
            <div className="flex flex-col gap-2">
              {blueprint.blocks.map((block, index) => (
                <div
                  key={block.id}
                  className="flex flex-col gap-2 rounded-md border border-line bg-surface p-3"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-2">
                      <Tag>{blockTypeLabel(block.type)}</Tag>
                      <span className="truncate font-mono text-xs text-fg2">{block.id}</span>
                    </div>
                    {!readOnly && (
                      <div className="flex items-center gap-1">
                        <IconButton
                          size="sm"
                          kind="ghost"
                          icon={ArrowUp}
                          label={t("Move {name} up", { name: block.id })}
                          disabled={index === 0}
                          onClick={() => moveBlock(index, -1)}
                        />
                        <IconButton
                          size="sm"
                          kind="ghost"
                          icon={ArrowDown}
                          label={t("Move {name} down", { name: block.id })}
                          disabled={index === blueprint.blocks.length - 1}
                          onClick={() => moveBlock(index, 1)}
                        />
                        <IconButton
                          size="sm"
                          kind="ghost"
                          icon={Trash2}
                          label={t("Remove {name}", { name: block.id })}
                          onClick={() => removeBlock(index)}
                        />
                      </div>
                    )}
                  </div>

                  {"label" in block && block.type !== "note" && (
                    <Field label={t("Label")}>
                      <Input
                        value={block.label}
                        disabled={readOnly}
                        onChange={(e) => updateBlock(index, { label: e.target.value })}
                      />
                    </Field>
                  )}

                  {block.type === "note" && (
                    <Field label={t("Note text")}>
                      <Textarea
                        value={block.text}
                        disabled={readOnly}
                        onChange={(e) => updateBlock(index, { text: e.target.value })}
                      />
                    </Field>
                  )}

                  {block.type === "counter" && (
                    <Field label={t("Starting value")}>
                      <Input
                        type="number"
                        disabled={readOnly}
                        value={
                          typeof blueprint.initialState[block.stateKey] === "number"
                            ? Number(blueprint.initialState[block.stateKey])
                            : 0
                        }
                        onChange={(e) =>
                          onChange({
                            ...blueprint,
                            initialState: {
                              ...blueprint.initialState,
                              [block.stateKey]: Number(e.target.value),
                            },
                          })
                        }
                      />
                    </Field>
                  )}
                  {block.type === "counter" && (
                    <div className="grid grid-cols-3 gap-2 narrow:grid-cols-1">
                      <Field label={t("Step")}>
                        <Input
                          type="number"
                          value={block.step ?? 1}
                          disabled={readOnly}
                          onChange={(e) => updateBlock(index, { step: Number(e.target.value) || 1 })}
                        />
                      </Field>
                      <Field label={t("Minimum")}>
                        <Input
                          type="number"
                          value={block.min ?? 0}
                          disabled={readOnly}
                          onChange={(e) => updateBlock(index, { min: Number(e.target.value) })}
                        />
                      </Field>
                      <Field label={t("Maximum")} optional>
                        <Input
                          type="number"
                          value={block.max ?? ""}
                          disabled={readOnly}
                          onChange={(e) =>
                            updateBlock(index, {
                              max: e.target.value === "" ? undefined : Number(e.target.value),
                            })
                          }
                        />
                      </Field>
                    </div>
                  )}
                </div>
              ))}
            </div>
          </Section>
        </>
      )}

      <Section title={t("Local safety check")} className="mb-0">
        {findings.length === 0 ? (
          <div className="flex items-start gap-2 rounded-md border border-line bg-surface px-3 py-2.5 text-sm">
            <ShieldCheck size={16} aria-hidden className="mt-0.5 shrink-0 text-accent-text" />
            <div>
              <p className="font-medium">{t("No secrets or unsafe markup found.")}</p>
              <p className="text-fg2">{t("Saving changes here never updates a shared snapshot.")}</p>
            </div>
          </div>
        ) : (
          <ul className="flex flex-col gap-2" aria-label={t("Safety warnings")}>
            {findings.map((f, i) => (
              <li
                key={`${f.code}-${f.where}-${i}`}
                className="flex items-start gap-2 rounded-md border border-line-strong bg-surface px-3 py-2.5 text-sm"
              >
                <ShieldAlert
                  size={16}
                  aria-hidden
                  className={
                    f.severity === "error" ? "mt-0.5 shrink-0 text-fail" : "mt-0.5 shrink-0 text-wait"
                  }
                />
                <div className="min-w-0">
                  <p className="font-medium">{f.where}</p>
                  <p className="text-fg2">{f.detail}</p>
                </div>
              </li>
            ))}
          </ul>
        )}
      </Section>
    </div>
  );
}

function blockTypeLabel(type: AppBlock["type"]): string {
  switch (type) {
    case "metric":
      return t("Metric");
    case "counter":
      return t("Counter");
    case "text_input":
      return t("Text field");
    case "toggle":
      return t("Toggle");
    case "choice":
      return t("Choice");
    case "checklist":
      return t("Checklist");
    case "action_button":
      return t("Button");
    case "note":
      return t("Note");
  }
}
