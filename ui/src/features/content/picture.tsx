/**
 * Edit a photo without changing the original: crop, size for a place, turn, words on it, and the
 * background taken away. The steps are kept in order and can be taken out again; each save makes a
 * new picture in the library from them.
 */
import { useState } from "react";
import type { Asset, ContentProject, Rect, PictureStep } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Checkbox,
  ErrorNote,
  Field,
  Input,
  List,
  Row,
  Section,
  Segmented,
  Select,
  bytes,
  toast,
} from "@/kit";
import { go } from "@/shell/router";
import { useCan, useMay } from "@/shell/role";
import { ThumbOf, TOPICS } from "./common";
import { MarkUp } from "./markup";
import { Preview } from "./design";

type Doc = { source?: string | null; steps?: PictureStep[] };

/** Start editing a picture from the library. */
export function EditPicture({ asset }: { asset: Asset }) {
  const may = useMay("content.image_edit");
  const start = useAction("content.image_edit", {
    onSuccess: (r) => go(`/content/projects/${r.project.id}`),
  });
  if (!may || asset.kind !== "image") return null;
  return (
    <Button
      size="sm"
      kind="ghost"
      busy={start.isPending}
      aria-label={t("Edit {name}", { name: asset.name })}
      onClick={() => start.mutate({ asset_id: asset.id, ops: [], title: asset.name })}
    >
      {t("Edit")}
    </Button>
  );
}

const PLACE: Record<string, string> = { top: "At the top", middle: "In the middle", bottom: "At the bottom" };
const BAND: Record<string, Rect> = {
  top: { x: 0.06, y: 0.05, w: 0.88, h: 0.22 },
  middle: { x: 0.06, y: 0.39, w: 0.88, h: 0.22 },
  bottom: { x: 0.06, y: 0.73, w: 0.88, h: 0.22 },
};

/** One step in plain words. */
function stepWords(s: PictureStep, presets: Record<string, string>): string {
  if (!("op" in s)) return t("Colours adjusted");
  switch (s.op) {
    case "crop":
      return t("Cropped to {w}% by {h}%", { w: Math.round(s.rect.w * 100), h: Math.round(s.rect.h * 100) });
    case "format":
      return t("Sized for {place}", { place: (s.preset && presets[s.preset]) ?? s.preset ?? "" });
    case "resize":
      return t("Resized to {w} wide", { w: s.width });
    case "rotate":
      return t("Turned a quarter, {n} times", { n: s.quarter_turns });
    case "text":
      return t("Words: {text}", { text: s.text });
    case "markup":
      return t("Picture marks · {n}", { n: s.marks.length });
    case "remove_background":
      return t("Background taken away");
    default:
      return t("Other change: {kind}", { kind: s.op });
  }
}

export default function PictureBody({ p }: { p: ContentProject }) {
  const can = useCan();
  const doc = (p.body ?? {}) as Doc;
  const steps = doc.steps ?? [];
  const presets = useOp("content.presets", {}, { topics: TOPICS });
  const names = Object.fromEntries((presets.data ?? []).map((x) => [x.id, x.title]));
  const edit = useAction("content.image_edit", {
    quiet: true,
    onSuccess: () => toast({ title: t("Saved, and a new picture is in the library"), tone: "done" }),
  });
  const mine = can("content.image_edit");
  const apply = (next: PictureStep[]) =>
    doc.source &&
    edit.mutate({ asset_id: doc.source, project_id: p.id, version: p.version, ops: next, export: "png" });
  return (
    <>
      <Section title={t("Picture")}>
        <div className="flex flex-col gap-6 sm:flex-row">
          <div className="flex gap-3 sm:flex-col">
            {doc.source && !steps.length ? (
              <div className="w-full max-w-80 shrink-0 sm:w-80">
                <ThumbOf id={doc.source} whole label={t("The original")} />
              </div>
            ) : (
              <Preview p={p} />
            )}
            {doc.source && steps.length > 0 && (
              <div className="w-24">
                <ThumbOf id={doc.source} whole label={t("The original")} />
                <p className="mt-1 text-xs text-mute">{t("The original stays as it was.")}</p>
              </div>
            )}
          </div>
          <div className="min-w-0 flex-1">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-sm font-medium">{t("Changes, in order")}</h3>
              {mine && doc.source && can("content.picture_preview") && (
                <MarkUp key={p.id} project={p} steps={steps} source={doc.source} busy={edit.isPending} />
              )}
            </div>
            {steps.length === 0 ? (
              <p className="text-sm text-mute">{t("None yet")}</p>
            ) : (
              <List>
                {steps.map((s, n) => (
                  <Row
                    showActions
                    key={n}
                    title={stepWords(s, names)}
                    actions={
                      mine && (
                        <Button
                          size="sm"
                          kind="ghost"
                          busy={edit.isPending}
                          onClick={() => apply(steps.filter((_, j) => j !== n))}
                        >
                          {t("Take out")}
                        </Button>
                      )
                    }
                  />
                ))}
              </List>
            )}
            {edit.error && <ErrorNote error={edit.error} />}
          </div>
        </div>
      </Section>
      {mine && doc.source && <AddStep busy={edit.isPending} onAdd={(s) => apply([...steps, s])} />}
    </>
  );
}

type Kind = "crop" | "format" | "rotate" | "text" | "remove_background";

function AddStep({ onAdd, busy }: { onAdd: (s: PictureStep) => void; busy: boolean }) {
  const [kind, setKind] = useState<Kind>("crop");
  const presets = useOp("content.presets", {}, { topics: TOPICS });
  const [crop, setCrop] = useState({ x: "0", y: "0", w: "100", h: "100" });
  const [preset, setPreset] = useState("instagram_square");
  const [turns, setTurns] = useState("1");
  const [text, setText] = useState("");
  const [place, setPlace] = useState("bottom");
  const [box, setBox] = useState(true);
  const pct = (v: string) => Number(v) / 100;
  const cropRect = { x: pct(crop.x), y: pct(crop.y), w: pct(crop.w), h: pct(crop.h) };
  const cropBad =
    cropRect.x < 0 ||
    cropRect.y < 0 ||
    cropRect.w <= 0 ||
    cropRect.h <= 0 ||
    cropRect.x + cropRect.w > 1 ||
    cropRect.y + cropRect.h > 1;
  const step: PictureStep | null =
    kind === "crop"
      ? { op: "crop", rect: cropRect }
      : kind === "format"
        ? { op: "format", preset, mode: "smart" }
        : kind === "rotate"
          ? { op: "rotate", quarter_turns: Number(turns) }
          : kind === "text"
            ? {
                op: "text",
                text: text.trim(),
                rect: BAND[place],
                style: {
                  colour: "auto",
                  ...(box ? { background: "#000000AA", padding: 24, radius: 12 } : {}),
                },
              }
            : { op: "remove_background" };
  const why =
    kind === "crop" && cropBad
      ? t("The crop must stay inside the picture")
      : kind === "text" && !text.trim() && t("Write the words first");
  return (
    <Section title={t("Add a change")}>
      <form
        className="flex max-w-xl flex-col gap-4"
        aria-label={t("Add a change")}
        onSubmit={(e) => {
          e.preventDefault();
          if (step && !why) onAdd(step);
        }}
      >
        <Segmented
          label={t("Kind of change")}
          value={kind}
          onChange={(v) => setKind(v as Kind)}
          options={[
            { value: "crop", label: t("Crop") },
            { value: "format", label: t("Size") },
            { value: "rotate", label: t("Turn") },
            { value: "text", label: t("Words") },
            { value: "remove_background", label: t("Background") },
          ]}
        />
        {kind === "crop" && (
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            {(
              [
                ["x", "From the left, %"],
                ["y", "From the top, %"],
                ["w", "Width, %"],
                ["h", "Height, %"],
              ] as const
            ).map(([k, label]) => (
              <Field key={k} label={t(label)}>
                <Input
                  type="number"
                  min={0}
                  max={100}
                  value={crop[k]}
                  onChange={(e) => setCrop({ ...crop, [k]: e.target.value })}
                />
              </Field>
            ))}
          </div>
        )}
        {kind === "format" && (
          <Field label={t("Where it goes")} hint={t("The picture is framed to keep what matters in it.")}>
            <Select
              value={preset}
              onChange={setPreset}
              options={(presets.data ?? [])
                .filter((x) => x.media !== "video")
                .map((x) => ({ value: x.id, label: `${x.title} · ${x.width} × ${x.height}` }))}
            />
          </Field>
        )}
        {kind === "rotate" && (
          <Field label={t("Turn clockwise")}>
            <Select
              value={turns}
              onChange={setTurns}
              options={[
                { value: "1", label: t("A quarter") },
                { value: "2", label: t("Half") },
                { value: "3", label: t("Three quarters") },
              ]}
            />
          </Field>
        )}
        {kind === "text" && (
          <>
            <Field label={t("Words")}>
              <Input value={text} onChange={(e) => setText(e.target.value)} />
            </Field>
            <Field label={t("Where")}>
              <Select
                value={place}
                onChange={setPlace}
                options={Object.entries(PLACE).map(([v, l]) => ({ value: v, label: t(l) }))}
              />
            </Field>
            <Checkbox label={t("On a dark box, so it can be read")} checked={box} onChange={setBox} />
          </>
        )}
        {kind === "remove_background" && <Matte />}
        <div>
          <Button type="submit" kind="primary" busy={busy} why={why}>
            {t("Add and save")}
          </Button>
        </div>
      </form>
    </Section>
  );
}

/** Taking the background away needs a small model on this computer; say what it is before fetching it. */
function Matte() {
  const tools = useOp("content.tools", {}, { topics: TOPICS });
  const can = useCan();
  const install = useAction("content.tool_install", { quiet: true });
  const m = tools.data?.find((x) => x.name === "model:u2netp");
  if (!m || m.installed)
    return <p className="text-sm text-fg2">{t("The background is taken away on this computer.")}</p>;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-line p-3 text-sm">
      <p>{t("This needs {title}, which is not on this computer yet.", { title: m.title })}</p>
      <p className="text-fg2">{said(m.enables)}</p>
      <p className="text-fg2">
        {[m.size_bytes ? bytes(m.size_bytes) : null, t("Licence: {licence}", { licence: m.licence }), m.url]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {can("content.tool_install") && m.installable && (
        <div>
          <Button
            size="sm"
            busy={install.isPending}
            onClick={() => install.mutate({ name: m.name, agree: true })}
          >
            {t("Fetch it")}
          </Button>
        </div>
      )}
      {install.error && <ErrorNote error={install.error} />}
    </div>
  );
}
