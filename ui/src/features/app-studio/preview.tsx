/**
 * Safe, non-executable declarative preview for App Studio mini apps.
 * Renders only validated React controls over local in-memory state. Never runs code or HTML.
 */
import { Minus, Plus, RotateCcw, ShieldCheck } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Button, Checkbox, IconButton, Input, Segmented, Status, Switch, Tag, cx } from "@/kit";
import {
  type ActionButtonBlock,
  type AppAccent,
  type AppBlock,
  type AppBlueprint,
  type AppState,
  type ChecklistItem,
  type LocalPreviewAction,
  type ProjectMeta,
  applyPreviewAction,
  computeMetricValue,
  createInitialState,
  interpolateText,
} from "./model";
import { checkRuntimeSupport } from "./runner";

const ACCENT_BORDER: Record<AppAccent, string> = {
  jade: "border-t-2 border-t-accent",
  ink: "border-t-2 border-t-fg",
  amber: "border-t-2 border-t-wait",
  slate: "border-t-2 border-t-mute",
};

export function AppPreview({
  blueprint,
  meta,
  historicalVersion,
  onExitHistorical,
}: {
  blueprint: AppBlueprint;
  meta: Pick<ProjectMeta, "runtime" | "runtimeName">;
  historicalVersion?: number | null;
  onExitHistorical?: () => void;
}) {
  const support = checkRuntimeSupport(meta);
  const [state, setState] = useState<AppState>(() => createInitialState(blueprint));
  const [showState, setShowState] = useState(false);

  const dispatch = (action: LocalPreviewAction) => {
    setState((cur) => applyPreviewAction(blueprint, cur, action));
  };

  if (!support.supported) {
    return (
      <section aria-label={t("App preview")} className="flex flex-col gap-3 p-4">
        <div className="rounded-lg border border-line bg-surface p-4">
          <div className="mb-2 flex items-center gap-2">
            <Status tone="needs">{t("Preview unavailable")}</Status>
            <Tag>{support.runtime}</Tag>
          </div>
          <p className="font-medium">
            {t("This project uses {runtime}, which is not installed here.", { runtime: support.runtime })}
          </p>
          <p className="mt-1 text-sm text-fg2">
            {t("Local App Studio previews run declarative mini apps without external engines.")}
          </p>
        </div>
      </section>
    );
  }

  const metrics = blueprint.blocks.filter((b) => b.type === "metric");
  const controls = blueprint.blocks.filter((b) => b.type !== "metric");

  return (
    <section aria-label={t("App preview")} className="flex flex-col gap-4 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 text-sm text-fg2">
            <ShieldCheck size={15} aria-hidden className="text-accent-text" />
            {t("Local preview only")}
          </span>
          {historicalVersion != null && <Tag>{t("Viewing version {n}", { n: historicalVersion })}</Tag>}
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {historicalVersion != null && onExitHistorical && (
            <Button size="sm" onClick={onExitHistorical}>
              {t("Back to current")}
            </Button>
          )}
          <Button size="sm" kind="ghost" onClick={() => setShowState((v) => !v)}>
            {showState ? t("Hide state") : t("Inspect state")}
          </Button>
          <Button size="sm" kind="ghost" icon={RotateCcw} onClick={() => dispatch({ type: "reset" })}>
            {t("Reset preview")}
          </Button>
        </div>
      </div>

      {historicalVersion != null && (
        <div
          role="status"
          className="rounded-md border border-line-strong bg-inner px-3 py-2 text-sm text-fg2"
        >
          {t("You are previewing version {n} in read-only mode. Your saved app is unchanged.", {
            n: historicalVersion,
          })}
        </div>
      )}

      <div
        data-preview-surface
        className={cx(
          "flex flex-col gap-4 rounded-lg border border-line bg-surface p-4",
          ACCENT_BORDER[blueprint.accent],
        )}
      >
        <div>
          <h2 className="text-lg font-semibold">{blueprint.title}</h2>
          {blueprint.subtitle && <p className="mt-0.5 text-sm text-fg2">{blueprint.subtitle}</p>}
        </div>

        {metrics.length > 0 && (
          <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
            {metrics.map((m) => (
              <div key={m.id} className="rounded-md border border-line bg-bg px-3 py-2.5">
                <div className="text-xs text-fg2">{m.label}</div>
                <div className="nums mt-1 text-xl font-semibold" data-metric-id={m.id}>
                  {computeMetricValue(m, state)}
                </div>
              </div>
            ))}
          </div>
        )}

        <div className="flex flex-col gap-4">
          {controls.map((block) => (
            <BlockView key={block.id} block={block} state={state} dispatch={dispatch} />
          ))}
        </div>
      </div>

      {showState && (
        <div className="rounded-md border border-line bg-inner p-3">
          <p className="mb-2 text-xs font-medium text-fg2">{t("Live preview state")}</p>
          <pre className="overflow-x-auto font-mono text-xs text-fg">{JSON.stringify(state, null, 2)}</pre>
        </div>
      )}
    </section>
  );
}

function BlockView({
  block,
  state,
  dispatch,
}: {
  block: AppBlock;
  state: AppState;
  dispatch: (a: LocalPreviewAction) => void;
}) {
  switch (block.type) {
    case "metric":
      return null;
    case "counter": {
      const value = typeof state[block.stateKey] === "number" ? (state[block.stateKey] as number) : 0;
      const step = block.step ?? 1;
      const atMin = block.min !== undefined && value <= block.min;
      const atMax = block.max !== undefined && value >= block.max;
      return (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-bg px-3 py-2">
          <span className="font-medium">{block.label}</span>
          <div className="flex items-center gap-2">
            <IconButton
              size="sm"
              icon={Minus}
              label={t("Decrease {label}", { label: block.label })}
              disabled={atMin}
              onClick={() =>
                dispatch({
                  type: "increment",
                  key: block.stateKey,
                  delta: -step,
                  min: block.min,
                  max: block.max,
                })
              }
            />
            <span className="nums min-w-10 text-center font-semibold" data-counter-id={block.id}>
              {value}
            </span>
            <IconButton
              size="sm"
              icon={Plus}
              label={t("Increase {label}", { label: block.label })}
              disabled={atMax}
              onClick={() =>
                dispatch({
                  type: "increment",
                  key: block.stateKey,
                  delta: step,
                  min: block.min,
                  max: block.max,
                })
              }
            />
          </div>
        </div>
      );
    }
    case "text_input": {
      const text = typeof state[block.stateKey] === "string" ? (state[block.stateKey] as string) : "";
      const addItem = () => {
        if (!block.addToListKey || !text.trim()) return;
        dispatch({
          type: "add_item",
          listKey: block.addToListKey,
          label: text,
          clearTextKey: block.stateKey,
        });
      };
      return (
        <div className="flex flex-col gap-1.5">
          <label htmlFor={`preview-${block.id}`} className="font-medium">
            {block.label}
          </label>
          <div className="flex gap-2 narrow:flex-col">
            <Input
              id={`preview-${block.id}`}
              value={text}
              placeholder={block.placeholder}
              onChange={(e) => dispatch({ type: "set", key: block.stateKey, value: e.target.value })}
              onKeyDown={(e) => {
                if (e.key === "Enter" && block.addToListKey) {
                  e.preventDefault();
                  addItem();
                }
              }}
            />
            {block.addToListKey && (
              <Button className="shrink-0" disabled={!text.trim()} onClick={addItem}>
                {block.addLabel || t("Add")}
              </Button>
            )}
          </div>
        </div>
      );
    }
    case "toggle": {
      const checked = Boolean(state[block.stateKey]);
      return (
        <Switch
          checked={checked}
          onChange={(v) => dispatch({ type: "set", key: block.stateKey, value: v })}
          label={block.label}
          hint={block.hint}
        />
      );
    }
    case "choice": {
      const value =
        typeof state[block.stateKey] === "string"
          ? (state[block.stateKey] as string)
          : (block.options[0]?.value ?? "");
      return (
        <div className="flex flex-col gap-1.5">
          <span className="font-medium">{block.label}</span>
          <Segmented
            label={block.label}
            value={value}
            onChange={(v) => dispatch({ type: "set", key: block.stateKey, value: v })}
            options={block.options.map((o) => ({ value: o.value, label: o.label }))}
          />
        </div>
      );
    }
    case "checklist": {
      const all = Array.isArray(state[block.stateKey]) ? (state[block.stateKey] as ChecklistItem[]) : [];
      const filter = block.filterKey ? String(state[block.filterKey] ?? "all") : "all";
      const visible = all.filter((item) =>
        filter === "open" ? !item.done : filter === "done" ? item.done : true,
      );
      return (
        <div className="flex flex-col gap-2">
          <span className="font-medium">{block.label}</span>
          {visible.length === 0 ? (
            <p className="rounded-md border border-line bg-bg px-3 py-2 text-sm text-fg2">
              {block.emptyText || t("No items yet.")}
            </p>
          ) : (
            <ul className="flex flex-col gap-1.5">
              {visible.map((item) => (
                <li
                  key={item.id}
                  className="flex items-center justify-between gap-2 rounded-md border border-line bg-bg px-3 py-2"
                >
                  <Checkbox
                    checked={item.done}
                    onChange={() => dispatch({ type: "toggle_item", listKey: block.stateKey, id: item.id })}
                    label={item.label}
                  />
                </li>
              ))}
            </ul>
          )}
        </div>
      );
    }
    case "action_button":
      return <ActionButtonView block={block} dispatch={dispatch} />;
    case "note": {
      const rendered = interpolateText(block.text, state);
      return (
        <div className="rounded-md border border-line bg-bg px-3 py-2.5 text-sm">
          {block.label && <div className="mb-1 text-xs font-medium text-fg2">{block.label}</div>}
          <p className="whitespace-pre-wrap text-fg">{rendered}</p>
        </div>
      );
    }
  }
}

function ActionButtonView({
  block,
  dispatch,
}: {
  block: ActionButtonBlock;
  dispatch: (a: LocalPreviewAction) => void;
}) {
  const run = () => {
    if (block.action === "reset_state") {
      dispatch({ type: "reset" });
    } else if (block.action === "clear_done" && block.stateKey) {
      dispatch({ type: "clear_done", listKey: block.stateKey });
    } else if (block.action === "set_state" && block.stateKey && block.value !== undefined) {
      dispatch({ type: "set", key: block.stateKey, value: block.value });
    } else if (block.action === "increment" && block.stateKey) {
      dispatch({ type: "increment", key: block.stateKey, delta: block.delta ?? 1 });
    }
  };
  return (
    <div>
      <Button size="sm" onClick={run}>
        {block.label}
      </Button>
    </div>
  );
}
