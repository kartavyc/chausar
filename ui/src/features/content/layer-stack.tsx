import { ArrowDown, ArrowUp, Image, Lock, LockOpen, Square, Type } from "lucide-react";
import { useEffect, useRef } from "react";
import { t } from "@/i18n";
import { IconButton } from "@/kit";
import { ThumbOf } from "./common";
import type { Layer } from "./canvas";

const colour = (value?: string | null) =>
  value && /^#(?:[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value) ? value : undefined;
const fill = (text: string, slots: Record<string, string>) =>
  text.replace(/\{\{([^{}]+)\}\}/g, (_, name: string) => slots[name] || name);

function Sample({ layer, slots }: { layer: Layer; slots: Record<string, string> }) {
  if (layer.op === "text") return <Type size={14} />;
  if (layer.op === "image") {
    const id = fill(layer.asset_id ?? "", slots);
    return id && !id.includes("{") && id !== "photo" ? <ThumbOf id={id} small /> : <Image size={15} />;
  }
  if (layer.op === "gradient") {
    const a = colour(layer.from),
      b = colour(layer.to);
    return a && b ? (
      <span
        className="size-full"
        style={{ backgroundImage: `linear-gradient(${(layer.angle ?? 0) + 90}deg,${a},${b})` }}
      />
    ) : (
      <Square size={14} />
    );
  }
  if (layer.op === "shape" && colour(layer.fill))
    return (
      <span
        className={layer.shape === "ellipse" ? "size-5 rounded-full" : "size-5 rounded-xs"}
        style={{ backgroundColor: colour(layer.fill) }}
      />
    );
  return <Square size={14} />;
}

/** The last drawing step is the top visible layer. Move the exact step and keep it selected. */
export function LayerStack({
  steps,
  slots,
  index,
  select,
  move,
  locked,
  toggle,
}: {
  steps: Layer[];
  slots: Record<string, string>;
  index: number;
  select: (n: number) => void;
  move: (from: number, to: number) => void;
  locked: Set<Layer>;
  toggle: (step: Layer) => void;
}) {
  const active = useRef<HTMLLIElement>(null);
  useEffect(() => {
    const item = active.current;
    const list = item?.parentElement;
    if (!item || !list) return;
    if (item.offsetTop < list.scrollTop) list.scrollTop = item.offsetTop;
    if (item.offsetTop + item.offsetHeight > list.scrollTop + list.clientHeight)
      list.scrollTop = item.offsetTop + item.offsetHeight - list.clientHeight;
  }, [index, steps.length]);
  if (!steps.length) return null;
  return (
    <div className="min-w-0">
      <ol
        aria-label={t("Layer order")}
        className="relative max-h-48 overflow-y-auto rounded-lg border border-line divide-y divide-line"
      >
        {steps
          .map((layer, n) => {
            const name =
              layer.op === "text"
                ? fill(layer.text, slots) || t("Text")
                : layer.op === "image"
                  ? layer.logo
                    ? t("Logo") + " · " + layer.logo
                    : t("Photo")
                  : layer.op === "shape"
                    ? t("Shape")
                    : layer.op === "gradient"
                      ? t("Gradient")
                      : t("Adjustments");
            const selected = n === index;
            const fixed = locked.has(layer);
            return (
              <li
                key={n}
                ref={selected ? active : undefined}
                className={`flex items-center p-1 gap-1 ${selected ? "bg-accent-soft text-accent-text" : "bg-surface"}`}
              >
                <button
                  type="button"
                  className="flex items-center text-left rounded-md flex-1 min-w-0 p-1 gap-2 hover:bg-inner"
                  aria-pressed={selected}
                  onClick={() => select(selected ? -1 : n)}
                >
                  <span
                    aria-hidden
                    className="flex items-center justify-center size-7 shrink-0 overflow-clip rounded-md border border-line bg-inner"
                  >
                    <Sample layer={layer} slots={slots} />
                  </span>
                  <span className="truncate text-sm" title={name}>
                    {name}
                  </span>
                </button>
                {selected && !fixed && (
                  <>
                    <IconButton
                      size="sm"
                      icon={ArrowUp}
                      label={t("Move forward")}
                      disabled={n === steps.length - 1}
                      onClick={() => move(n, n + 1)}
                    />
                    <IconButton
                      size="sm"
                      icon={ArrowDown}
                      label={t("Move back")}
                      disabled={n === 0}
                      onClick={() => move(n, n - 1)}
                    />
                  </>
                )}
                <IconButton
                  size="sm"
                  icon={fixed ? Lock : LockOpen}
                  label={fixed ? t("Unlock layer {n}", { n: n + 1 }) : t("Lock layer {n}", { n: n + 1 })}
                  onClick={() => toggle(layer)}
                />
              </li>
            );
          })
          .reverse()}
      </ol>
      {steps.some((s) => locked.has(s)) && (
        <p className="mt-1.5 text-xs text-mute">
          {t("Locks protect layout while this editor is open. Shared text and photo fields still apply.")}
        </p>
      )}
    </div>
  );
}
