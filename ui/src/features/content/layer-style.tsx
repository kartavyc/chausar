import { RotateCcw } from "lucide-react";
import { useState } from "react";
import { Matte } from "./matte";
import { t } from "@/i18n";
import { Button, Checkbox, Field, IconButton, Segmented, Select } from "@/kit";
import type { Layer } from "./canvas";
import type { TextStyle } from "@/contracts";

export function Range({
  label,
  value,
  max = 100,
  min = 0,
  step = 1,
  reset,
  percent,
  change,
}: {
  label: string;
  value: number;
  max?: number;
  min?: number;
  step?: number;
  reset?: number;
  percent?: boolean;
  change: (n: number) => void;
}) {
  const [typing, type] = useState<string>();
  const slider = (
    <input
      type="range"
      aria-label={label}
      aria-valuetext={percent ? value + "%" : undefined}
      className="block h-6 w-full min-w-0 accent-accent"
      min={min}
      max={max}
      value={value}
      step={step}
      onChange={(e) => change(Number(e.target.value))}
    />
  );
  if (reset === undefined)
    return (
      <label className="block text-sm">
        {label} · <span className="nums">{value}</span>
        {slider}
      </label>
    );
  return (
    <div className="min-w-0 text-sm">
      <div className="flex items-center justify-between gap-1">
        <span className="wrap-anywhere">{label}</span>
        <IconButton
          size="sm"
          icon={RotateCcw}
          label={t("Reset {label}", { label })}
          disabled={value === reset}
          onClick={() => change(reset)}
        />
      </div>
      <div className="flex items-center gap-2">
        {slider}
        <div className="flex shrink-0 items-center gap-0.5 text-xs text-fg2 nums">
          <input
            type="number"
            aria-label={t("{label} value", { label })}
            className="w-12 rounded-md border border-line bg-inner px-1 py-1 text-center text-fg [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
            min={min}
            max={max}
            step={step}
            value={typing ?? value}
            onChange={({ currentTarget: el }) => {
              type(el.value);
              if (el.value && el.validity.valid) change(el.valueAsNumber);
            }}
            onBlur={() => type(undefined)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                e.currentTarget.blur();
              }
            }}
          />
          {percent && "%"}
        </div>
      </div>
    </div>
  );
}
function Colour({
  label,
  value,
  onChange,
  transparent = false,
}: {
  label: string;
  value?: string | null;
  onChange: (v: string) => void;
  transparent?: boolean;
}) {
  const hex = value?.match(/^#[\da-f]{6}([\da-f]{2})?$/i)?.[0] ?? "#000000";
  const alpha = hex.slice(7);
  return (
    <div className="min-w-0 space-y-1">
      <label className="flex flex-wrap items-center gap-2 text-sm">
        {label}
        <input
          type="color"
          className="w-9"
          value={hex.slice(0, 7)}
          onChange={(e) => onChange(e.target.value + alpha)}
        />
        <span className="text-xs text-fg2">{value}</span>
      </label>
      {transparent && (
        <Range
          label={t("Opacity")}
          value={Math.round((parseInt(alpha || "ff", 16) * 100) / 255)}
          change={(n) =>
            onChange(
              hex.slice(0, 7) +
                Math.round((n * 255) / 100)
                  .toString(16)
                  .padStart(2, "0"),
            )
          }
        />
      )}
    </div>
  );
}
export function LayerStyle({ layer, put }: { layer: Layer; put: (l: Layer) => void }) {
  if (layer.op === "text") {
    const style = layer.style ?? {};
    const update = (patch: TextStyle) => put({ ...layer, style: { ...style, ...patch } });
    return (
      <>
        <div className="flex flex-wrap gap-2">
          <Segmented
            className="h-auto! min-h-8 flex-wrap"
            label={t("Text alignment")}
            value={style.align ?? "centre"}
            onChange={(align) => update({ align })}
            options={[
              { value: "left", label: t("Left") },
              { value: "centre", label: t("Centre") },
              { value: "right", label: t("Right") },
            ]}
          />
          <Segmented
            className="h-auto! min-h-8 flex-wrap"
            label={t("Vertical alignment")}
            value={style.valign ?? "middle"}
            onChange={(valign) => update({ valign })}
            options={[
              { value: "top", label: t("Top") },
              { value: "middle", label: t("Middle") },
              { value: "bottom", label: t("Bottom") },
            ]}
          />
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <Colour label={t("Colour")} value={style.colour} onChange={(colour) => update({ colour })} />
          <Button size="sm" kind="ghost" onClick={() => update({ colour: "auto" })}>
            {t("Auto contrast")}
          </Button>
        </div>
        <div className="flex flex-wrap gap-3">
          <Checkbox
            label={t("Uppercase")}
            checked={!!style.uppercase}
            onChange={(uppercase) => update({ uppercase })}
          />
          <Checkbox label={t("Shadow")} checked={!!style.shadow} onChange={(shadow) => update({ shadow })} />
          <Checkbox
            label={t("Text background")}
            checked={!!style.background}
            onChange={(on) => update({ background: on ? "#162231" : null, padding: on ? 14 : 0 })}
          />
        </div>
        {style.background && (
          <Colour
            label={t("Background")}
            value={style.background}
            onChange={(background) => update({ background })}
          />
        )}
        <Range
          label={t("Line spacing")}
          min={0.8}
          max={2}
          step={0.01}
          value={style.line_height ?? 1.25}
          change={(line_height) => update({ line_height })}
        />
      </>
    );
  }
  if (layer.op === "gradient")
    return (
      <>
        <div className="grid grid-cols-2 gap-3">
          <Colour
            label={t("Start colour")}
            value={layer.from}
            onChange={(from) => put({ ...layer, from })}
            transparent
          />
          <Colour
            label={t("End colour")}
            value={layer.to}
            onChange={(to) => put({ ...layer, to })}
            transparent
          />
        </div>
        <Range
          label={t("Angle")}
          max={360}
          value={layer.angle ?? 0}
          change={(angle) => put({ ...layer, angle })}
        />
      </>
    );
  if (layer.op !== "image" && layer.op !== "shape") return null;
  return (
    <>
      {layer.op === "image" ? (
        <>
          <Field label={t("Fit image")}>
            <Select
              value={layer.fit ?? "cover"}
              onChange={(fit) => put({ ...layer, fit })}
              options={[
                { value: "cover", label: t("Crop to fill") },
                { value: "contain", label: t("Show whole image") },
                { value: "fill", label: t("Stretch") },
              ]}
            />
          </Field>
          {layer.asset_id && (
            <details>
              <summary className="cursor-pointer text-sm font-medium">{t("Photo adjustments")}</summary>
              <div className="mt-3">
                <PhotoAdjustments layer={layer} put={put} />
              </div>
            </details>
          )}
        </>
      ) : (
        <>
          <Segmented
            className="h-auto! min-h-8 flex-wrap"
            label={t("Shape")}
            value={layer.shape ?? "rect"}
            onChange={(shape) =>
              put({
                ...layer,
                shape,
                ...(shape === "line"
                  ? { stroke: layer.fill ?? "#008662", stroke_width: 6 }
                  : { stroke: null, stroke_width: 0, fill: layer.fill ?? layer.stroke ?? "#008662" }),
              })
            }
            options={[
              { value: "rect", label: t("Rectangle") },
              { value: "ellipse", label: t("Ellipse") },
              { value: "line", label: t("Line") },
            ]}
          />
          {layer.shape === "line" ? (
            <>
              <Colour
                label={t("Colour")}
                value={layer.stroke}
                onChange={(stroke) => put({ ...layer, stroke })}
              />
              <Range
                label={t("Line width")}
                value={layer.stroke_width ?? 1}
                min={1}
                max={48}
                change={(stroke_width) => put({ ...layer, stroke_width })}
              />
            </>
          ) : (
            <Colour label={t("Fill")} value={layer.fill} onChange={(fill) => put({ ...layer, fill })} />
          )}
        </>
      )}
      <div className="grid grid-cols-2 gap-3">
        <Range
          label={t("Opacity")}
          value={Math.round((layer.opacity ?? 1) * 100)}
          change={(n) => put({ ...layer, opacity: n / 100 })}
        />
        {(layer.op === "image" || !layer.shape || layer.shape === "rect") && (
          <Range
            label={t("Round corners")}
            value={layer.radius ?? 0}
            max={180}
            change={(radius) => put({ ...layer, radius })}
          />
        )}
      </div>
    </>
  );
}

export type PhotoLayer = Extract<Layer, { op: "image" }>;
export function PhotoAdjustments({
  layer,
  put,
  cutout = false,
}: {
  layer: PhotoLayer;
  put: (layer: PhotoLayer) => void;
  cutout?: boolean;
}) {
  const [showBackground, show] = useState(cutout || !!layer.remove_background);
  const controls = [
    ["brightness", t("Brightness")],
    ["contrast", t("Contrast")],
    ["saturation", t("Saturation")],
    ["warmth", t("Warmth")],
  ] as const;
  return (
    <div className="flex flex-col gap-3">
      <div className="grid grid-cols-2 gap-x-4 gap-y-3">
        {controls.map(([key, label]) => (
          <Range
            key={key}
            label={label}
            value={layer.adjust?.[key] ?? 0}
            min={-100}
            reset={0}
            change={(value) => put({ ...layer, adjust: { ...layer.adjust, [key]: value } })}
          />
        ))}
      </div>
      <details
        className={cutout ? "order-first" : undefined}
        open={showBackground}
        onToggle={(e) => show(e.currentTarget.open)}
      >
        <summary className="cursor-pointer text-sm font-medium">{t("Background removal")}</summary>
        {showBackground && (
          <div className="mt-2">
            <Matte
              checked={!!layer.remove_background}
              onChange={(remove_background) => put({ ...layer, remove_background })}
            />
          </div>
        )}
      </details>
    </div>
  );
}
