import { useState } from "react";
import type { Clip, Frame, TextStyle, TransitionKind } from "@/contracts";
import { t } from "@/i18n";
import { Field, Segmented, Select, Textarea } from "@/kit";
import { Pick } from "./common";

type Controls = { c: Clip; change: (patch: Partial<Clip>) => void };
export const titleStyle: TextStyle = {
  size: 64,
  weight: 700,
  colour: "#FFFFFF",
  background: "#15181DE0",
  align: "centre",
  valign: "middle",
  padding: 16,
  radius: 14,
  shrink_to_fit: true,
};
function Slider({
  title,
  n,
  min,
  max,
  step = 1,
  unit = "",
  update,
}: {
  title: string;
  n: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  update: (n: number) => void;
}) {
  return (
    <label className="flex items-center gap-2 text-sm">
      <span className="w-24 shrink-0">{title}</span>
      <input
        aria-label={title}
        type="range"
        min={min}
        max={max}
        step={step}
        className="min-w-0 flex-1 accent-current"
        value={n}
        onChange={(e) => update(Number(e.target.value))}
      />
      <span className="nums w-16 text-right text-xs text-fg2">
        {n}
        {unit}
      </span>
    </label>
  );
}
export function TitleControls({ c, change }: Controls) {
  const style = c.style ?? { colour: "#FFFFFF", shadow: true };
  const rect = c.rect ?? { x: 0.08, y: 0.1, w: 0.84, h: 0.2 };
  const look = (p: TextStyle) => change({ style: { ...style, ...p } });
  return (
    <>
      <Field label={t("Title text")}>
        <Textarea
          rows={2}
          maxLength={400}
          value={c.text ?? ""}
          onChange={(e) => change({ text: e.target.value })}
        />
      </Field>
      <Segmented
        label={t("Title look")}
        value={!style.background ? "clear" : style.background === "#FFFFFFED" ? "light" : "dark"}
        onChange={(v) =>
          look(
            v === "dark"
              ? { background: titleStyle.background, colour: "#FFFFFF", shadow: false }
              : v === "light"
                ? { background: "#FFFFFFED", colour: "#15181D", shadow: false }
                : { background: null, colour: "#FFFFFF", shadow: true },
          )
        }
        options={[
          { value: "dark", label: t("Dark box") },
          { value: "light", label: t("Light box") },
          { value: "clear", label: t("Shadow") },
        ]}
      />
      <Slider
        title={t("Text size")}
        n={Math.round(style.size ?? 64)}
        min={8}
        max={240}
        update={(size) => look({ size })}
      />
      <Slider
        title={t("Box height")}
        n={Math.round(rect.h * 100)}
        min={8}
        max={90}
        unit="%"
        update={(v) => change({ rect: { ...rect, h: v / 100, y: Math.min(rect.y, 1 - v / 100) } })}
      />
      <Slider
        title={t("From top")}
        n={Math.round(rect.y * 100)}
        min={0}
        max={Math.floor(100 - rect.h * 100)}
        unit="%"
        update={(v) => change({ rect: { ...rect, y: v / 100 } })}
      />
      <p className="text-xs text-mute">
        {t("Long titles shrink to fit. Increase the box height to give them more room.")}
      </p>
    </>
  );
}
export function LogoControls({ c, change }: Controls) {
  const id = c.asset_id;

  const rect = c.rect;
  const [size, setSize] = useState(Math.round(100 * (rect?.w ?? 0.22)));
  const [corner, place] = useState(
    rect && rect.y > 0.45 ? (rect.x > 0.4 ? "br" : "bl") : rect && rect.x < 0.4 ? "tl" : "tr",
  );
  function adjust(width: number, pos: string) {
    const w = width / 100,
      h = 0.44;
    change({
      rect: { x: pos.endsWith("l") ? 0.05 : 0.95 - w, y: pos.startsWith("t") ? 0.05 : 0.95 - h, w, h },
    });
  }
  return (
    <>
      <Pick
        library
        one
        label={t("Pictures and designs")}
        chosen={id ? [id] : []}
        onChange={(ids) => {
          change({ asset_id: ids[0] ?? null });
          adjust(size, corner);
        }}
      />
      <Field label={t("Logo position")}>
        <Select
          value={corner}
          onChange={(v) => {
            place(v);
            adjust(size, v);
          }}
          options={[
            { value: "tl", label: t("Top left") },
            { value: "tr", label: t("Top right") },
            { value: "bl", label: t("Bottom left") },
            { value: "br", label: t("Bottom right") },
          ]}
        />
      </Field>
      <Slider
        title={t("Logo width")}
        unit="%"
        n={size}
        min={5}
        max={60}
        update={(w) => {
          setSize(w);
          adjust(w, corner);
        }}
      />
      <Slider
        title={t("Opacity")}
        unit="%"
        n={Math.round(100 * (c.opacity ?? 1))}
        min={1}
        max={100}
        update={(v) => change({ opacity: v / 100 })}
      />
    </>
  );
}

const center: Frame = { x: 0.5, y: 0.5, zoom: 1 };
const plus = { ...center, zoom: 1.4 };
export function PhotoControls({
  c,
  change,
  span,
  scrub,
}: Controls & { span: number; scrub: (position: number) => void }) {
  const motion = c.motion;
  const [point, target] = useState<"from" | "to">("from");
  const [preset, choose] = useState(c.fit === "contain_blur" ? "whole" : motion ? "custom" : "crop");
  function move(patch: Partial<Frame>) {
    if (!motion) return;
    change({ motion: { ...motion, [point]: { ...motion[point], ...patch } } });
    choose("custom");
    scrub(point === "from" ? 0 : span - 1);
  }
  const max = Math.min(span, 6000);
  return (
    <>
      <Field label={t("Camera movement")}>
        <Select
          value={preset}
          onChange={(v) => {
            choose(v);
            change({
              fit: v === "whole" ? "contain_blur" : "centre",
              motion:
                v === "whole" || v === "crop"
                  ? null
                  : v === "out"
                    ? { from: plus, to: center }
                    : v === "pan"
                      ? { from: { ...plus, x: 0.25 }, to: { ...plus, x: 0.75 } }
                      : v === "custom" && motion
                        ? motion
                        : { from: center, to: plus },
            });
            target("from");
            scrub(Math.floor(span / 2));
          }}
          options={[
            { value: "whole", label: t("Whole photo with blurred edges") },
            { value: "crop", label: t("Fill the frame") },
            { value: "in", label: t("Zoom in") },
            { value: "out", label: t("Zoom out") },
            { value: "pan", label: t("Pan to the right") },
            { value: "custom", label: t("Custom movement") },
          ]}
        />
      </Field>
      {motion && (
        <>
          <Segmented
            label={t("Focus point")}
            value={point}
            onChange={(v) => {
              target(v);
              scrub(v === "from" ? 0 : span - 1);
            }}
            options={[
              { value: "from", label: t("Start") },
              { value: "to", label: t("End") },
            ]}
          />
          <Slider
            title={t("Zoom")}
            n={Math.round(motion[point].zoom * 100)}
            unit="%"
            min={100}
            max={400}
            update={(v) => move({ zoom: v / 100 })}
          />
          <Slider
            title={t("Horizontal")}
            n={Math.round(motion[point].x * 100)}
            unit="%"
            min={0}
            max={100}
            update={(v) => move({ x: v / 100 })}
          />
          <Slider
            title={t("Vertical")}
            n={Math.round(motion[point].y * 100)}
            unit="%"
            min={0}
            max={100}
            update={(v) => move({ y: v / 100 })}
          />
        </>
      )}
      <Field label={t("Entrance")}>
        <Select<TransitionKind | "none">
          value={c.transition?.kind ?? "none"}
          onChange={(v) => {
            const ms = Math.min(c.transition?.ms ?? 500, max);
            change({ transition: v === "none" ? null : { kind: v, ms } });
            scrub(v === "none" ? 0 : Math.floor(ms / 2));
          }}
          options={[
            { value: "none", label: t("None") },
            { value: "crossfade", label: t("Fade in") },
            { value: "fade_black", label: t("Fade from black") },
            { value: "slide_left", label: t("Slide left") },
            { value: "slide_up", label: t("Slide up") },
          ]}
        />
      </Field>
      {c.transition && (
        <Slider
          title={t("Transition length")}
          n={c.transition.ms}
          unit=" ms"
          min={Math.min(50, max)}
          max={max}
          step={50}
          update={(ms) => {
            change({ transition: { kind: c.transition!.kind, ms } });
            scrub(Math.floor(ms / 2));
          }}
        />
      )}
      <p className="text-xs text-mute">
        {t("The picture moves inside its existing time. Other clips and sound stay in place.")}
      </p>
    </>
  );
}
