import { Play, Plus } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Button, Field, Input, Select } from "@/kit";
import { acceptsText, inputLimit } from "./controls";
import { type AppBlock, type AppBlueprint, type TestStep, MAX_CHECK_STEPS, MAX_ITEMS } from "./model";

type Action = Exclude<TestStep["kind"], "press_key"> | Extract<TestStep, { kind: "press_key" }>["key"];

function actions() {
  return {
    increment: t("Increase counter"),
    decrement: t("Decrease counter"),
    ArrowUp: t("Press up arrow"),
    ArrowDown: t("Press down arrow"),
    toggle: t("Toggle switch"),
    choose: t("Choose an option"),
    add_item: t("Add list item"),
    type: t("Type text"),
    Enter: t("Press Enter"),
    toggle_item: t("Check or uncheck a row"),
    press_action: t("Press action button"),
  } satisfies Record<Action, string>;
}

function supports(block: AppBlock, action: Action) {
  switch (action) {
    case "increment":
    case "decrement":
    case "ArrowUp":
    case "ArrowDown":
      return block.type === "counter";
    case "toggle":
      return block.type === "toggle";
    case "choose":
      return block.type === "choice";
    case "add_item":
    case "Enter":
      return block.type === "text_input" && !!block.addToListKey;
    case "type":
      return block.type === "text_input";
    case "toggle_item":
      return block.type === "checklist";
    case "press_action":
      return block.type === "action_button";
  }
}

function prepare(action: Action, block: AppBlock, value: string): TestStep | null {
  const blockId = block.id;
  switch (action) {
    case "ArrowUp":
    case "ArrowDown":
    case "Enter":
      return { kind: "press_key", blockId, key: action };
    case "add_item":
    case "type":
      if (block.type !== "text_input" || !value.trim() || !acceptsText(block, value)) return null;
      return action === "type"
        ? { kind: action, blockId, text: value }
        : { kind: action, blockId, label: value };
    case "toggle_item":
      return /^\d+$/.test(value) && Number(value) > 0 && Number(value) <= MAX_ITEMS
        ? { kind: action, blockId, index: Number(value) - 1 }
        : null;
    case "choose": {
      // Use the option position in the menu. A saved option value can itself be empty.
      const option = block.type === "choice" && block.options[Number(value)];
      return option ? { kind: action, blockId, value: option.value } : null;
    }
    default:
      return { kind: action, blockId };
  }
}

export function describe(step: TestStep, blocks: AppBlock[]) {
  const block = blocks.find((b) => b.id === step.blockId);
  const name = actions()[step.kind === "press_key" ? step.key : step.kind];
  const details = [name, block?.label || step.blockId];
  if (step.kind === "type") details.push(step.text);
  if (step.kind === "add_item") details.push(step.label);
  if (step.kind === "toggle_item") details.push(t("Row {n}", { n: step.index + 1 }));
  if (step.kind === "choose" && block?.type === "choice")
    details.push(block.options.find((o) => o.value === step.value)?.label ?? step.value);
  return details.join(" · ");
}

export function CustomSteps({
  blueprint: { blocks },
  onRun,
  onEdit,
}: {
  blueprint: AppBlueprint;
  onRun: (steps: TestStep[]) => void;
  onEdit: () => void;
}) {
  const [kind, setKind] = useState<Action>();
  const [target, setTarget] = useState("");
  const [value, setValue] = useState("");
  const [steps, setSteps] = useState<TestStep[]>([]);
  const names = actions();
  const available = (Object.keys(names) as Action[]).filter((k) => blocks.some((b) => supports(b, k)));
  const action = kind ?? available[0];
  if (!action) return <p className="text-sm text-fg2">{t("Add a control in Edit to try local steps.")}</p>;
  const targets = blocks.filter((b) => supports(b, action));
  const block = targets.find((b) => b.id === target) ?? targets[0]!;
  const step = prepare(action, block, value);
  const full = steps.length >= MAX_CHECK_STEPS;
  const update = (next: TestStep[]) => {
    setSteps(next);
    onEdit();
  };
  return (
    <>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,12rem),1fr))] gap-2">
        <Field label={t("Step action")}>
          <Select
            value={action}
            onChange={(k) => {
              setKind(k);
              setValue("");
            }}
            options={available.map((k) => ({ value: k, label: names[k] }))}
          />
        </Field>
        <Field label={t("Target control")}>
          <Select
            value={block.id}
            onChange={(id) => {
              setTarget(id);
              setValue("");
            }}
            options={targets.map((b) => ({
              value: b.id,
              label: targets.some((other) => other !== b && other.label === b.label)
                ? `${b.label} (${b.id})`
                : b.label || b.id,
            }))}
          />
        </Field>
      </div>
      {(action === "type" || action === "add_item") && block.type === "text_input" && (
        <Field
          label={action === "type" ? t("Text to type") : t("Item text")}
          hint={t("Use one line of up to {n} characters.", { n: inputLimit(block) })}
          error={value && !value.trim() ? t("Enter more than spaces.") : undefined}
        >
          <Input
            value={value}
            maxLength={inputLimit(block)}
            autoComplete="off"
            onChange={(e) => setValue(e.target.value)}
          />
        </Field>
      )}
      {action === "choose" && block.type === "choice" && (
        <Field label={t("Choose an option")}>
          <Select
            value={value || "0"}
            onChange={setValue}
            options={block.options.map((o, i) => ({ value: String(i), label: o.label }))}
          />
        </Field>
      )}
      {action === "toggle_item" && (
        <Field
          label={t("Visible row number")}
          hint={t("Count from 1 after applying the filter.")}
          error={value && !step ? t("Use a whole number from 1 to {n}.", { n: MAX_ITEMS }) : undefined}
        >
          <Input inputMode="numeric" value={value} onChange={(e) => setValue(e.target.value)} />
        </Field>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          icon={Plus}
          disabled={full || !step}
          onClick={() => {
            if (step && !full) {
              update([...steps, step]);
              setValue("");
            }
          }}
        >
          {t("Add step")}
        </Button>
        <Button size="sm" icon={Play} disabled={!steps.length} onClick={() => onRun(steps)}>
          {t("Run sequence")}
        </Button>
        {steps.length > 0 && (
          <>
            <Button size="sm" kind="ghost" onClick={() => update(steps.slice(0, -1))}>
              {t("Remove last step")}
            </Button>
            <Button size="sm" kind="ghost" onClick={() => update([])}>
              {t("Clear steps")}
            </Button>
          </>
        )}
      </div>
      <div aria-live="polite">
        {full && <p>{t("Reached step limit")}</p>}
        {steps.length > 0 && (
          <ol className="list-decimal space-y-1 pl-5 text-sm text-fg2">
            {steps.map((s, i) => (
              <li key={i}>{describe(s, blocks)}</li>
            ))}
          </ol>
        )}
      </div>
    </>
  );
}
