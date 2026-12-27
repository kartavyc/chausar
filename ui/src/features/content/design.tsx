/** A design made from a template: its words and photo, a preview, and versions with other words. */
import { Undo2, Redo2, Copy, Maximize2 } from "lucide-react";
import { useEffect, useState } from "react";
import type { ContentProject } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { confirm, Dialog, IconButton, Button, ErrorNote, Field, Input, Section, toast } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Canvas, Layers, type Layer } from "./canvas";
import { Lines, Pick, ThumbOf, TOPICS } from "./common";
import { slotWord } from "./templates";

import { type Doc, useDesignDraft, writeDraft } from "./draft";

/** The newest finished picture of this version, small. */
export function Preview({ p }: { p: ContentProject }) {
  const renders = useOp("content.renders", { id: p.id }, { topics: TOPICS });
  const done = renders.data?.filter((r) => r.state === "done" && r.asset_id && r.format !== "mp4");
  const now = done?.find((r) => r.project_version === p.version) ?? done?.[0];
  return (
    <div className="w-full max-w-80 shrink-0 sm:w-80">
      {now?.asset_id ? (
        <ThumbOf id={now.asset_id} whole label={t("Preview of {title}", { title: p.title })} />
      ) : (
        <div className="flex aspect-square w-full items-center justify-center rounded-lg border border-line bg-inner p-3 text-center text-xs text-mute">
          {t("Make a file below to see it")}
        </div>
      )}
      {now && now.project_version !== p.version && (
        <p className="mt-1 text-xs text-mute">{t("From version {n}", { n: now.project_version })}</p>
      )}
    </div>
  );
}

export default function DesignBody({
  p,
  draftKey,
  onDirty,
}: {
  p: ContentProject;
  draftKey: string;
  onDirty: (dirty: boolean) => void;
}) {
  const can = useCan();
  const editable = can("content.project_save");
  const editor = useDesignDraft(draftKey, (p.body ?? {}) as Doc, p.version);
  const { body, change, index, select, dirty, conflict } = editor;
  useEffect(() => onDirty(dirty), [onDirty, dirty]);
  const steps = body.steps ?? [];
  const slots = body.slots ?? {};
  const update = (next: Layer[], action?: string) => change({ ...body, steps: next }, action);
  const templates = useOp("content.templates", {}, { topics: TOPICS });
  const tpl = templates.data?.find((x) => x.id === body.template);
  const [proof, setProof] = useState(false);
  const [locked, setLocked] = useState<Set<Layer>>(() => new Set());
  const toggle = (step: Layer) =>
    setLocked((was) => {
      const next = new Set(was);
      if (!next.delete(step)) next.add(step);
      return next;
    });
  const active = steps[index];
  const fixed = active && locked.has(active);
  const save = useAction("content.project_save", {
    quiet: true,
    onSuccess: (saved) => {
      writeDraft(draftKey, null);
      if (saved.id !== p.id) go("/content/projects/" + saved.id);
      toast({
        title: saved.id === p.id ? t("Saved as a new version") : t("Saved a separate copy"),
        tone: "done",
      });
    },
  });
  const names = tpl?.slots ?? Object.keys(slots);
  const missing = tpl?.required.filter((s) => !slots[s]?.trim()) ?? [];
  const blocked = missing.length
    ? t("Fill in {what} first", { what: missing.map(slotWord).join(", ") })
    : undefined;
  const store = (copy: boolean) => {
    if (!editable || save.isPending || blocked || (!copy && (!dirty || conflict))) return;
    save.mutate(
      copy
        ? {
            kind: "design",
            title: t("{title} (copy)", { title: p.title }),
            parent_id: p.id,
            brand_id: p.brand_id,
            body,
          }
        : { id: p.id, version: p.version, body, note: t("Edited the design") },
    );
  };
  const canAdd = editable && steps.length < 64;
  const [addPhoto, showPhotos] = useState(false);
  const [picked, pick] = useState<string[]>([]);
  return (
    <>
      <Section title={t("Words and photo")}>
        <form
          aria-label={t("Words and photo")}
          className="space-y-4"
          onSubmit={(e) => {
            e.preventDefault();
            store(false);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && active && !(e.target instanceof HTMLInputElement)) {
              select(-1);
              return;
            }
            if (!editable || (!e.metaKey && !e.ctrlKey) || e.altKey || e.nativeEvent.isComposing) return;
            if (e.key.toLowerCase() === "s") {
              e.preventDefault();
              store(false);
            }
            if (
              e.key.toLowerCase() === "z" &&
              !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)
            ) {
              e.preventDefault();
              if (e.shiftKey) editor.redo();
              else editor.undo();
            }
          }}
        >
          {editable && (
            <div className="flex flex-wrap items-center gap-2 rounded-xl border border-line bg-surface p-2">
              <IconButton
                icon={Undo2}
                label={t("Undo")}
                disabled={!editor.canUndo || save.isPending}
                onClick={editor.undo}
              />
              <IconButton
                icon={Redo2}
                label={t("Redo")}
                disabled={!editor.canRedo || save.isPending}
                onClick={editor.redo}
              />
              <span className="mr-auto text-sm text-fg2" role="status">
                {dirty
                  ? editor.stored
                    ? editor.restored
                      ? t("Draft recovered in this tab")
                      : t("Draft kept in this tab")
                    : t("This tab could not keep a draft. Save before leaving.")
                  : tpl
                    ? said(tpl.title)
                    : p.title}
              </span>
              <IconButton icon={Maximize2} label={t("Enlarge preview")} onClick={() => setProof(true)} />
              {dirty && (
                <Button
                  size="sm"
                  kind="ghost"
                  disabled={save.isPending}
                  onClick={async () => {
                    if (
                      await confirm({
                        title: t("Discard this draft?"),
                        about: t("The last saved design will stay."),
                        action: t("Discard"),
                      })
                    )
                      editor.discard();
                  }}
                >
                  {t("Discard")}
                </Button>
              )}
              <Button
                size="sm"
                icon={Copy}
                kind={conflict ? "primary" : "plain"}
                busy={save.isPending}
                why={blocked}
                onClick={() => store(true)}
              >
                {t("Make a copy")}
              </Button>
              {!conflict && (
                <Button
                  size="sm"
                  type="submit"
                  kind="primary"
                  busy={save.isPending}
                  why={blocked ?? (!dirty && t("Nothing changed yet"))}
                >
                  {t("Save")}
                </Button>
              )}
            </div>
          )}
          {conflict && (
            <p role="alert" className="rounded-md border border-line p-3">
              {t(
                "A newer version was saved while you were editing. Make a copy to keep your work, or discard this draft to open the newer version.",
              )}
            </p>
          )}
          {save.error && <ErrorNote error={save.error} />}
          <fieldset disabled={save.isPending} className="grid min-w-0 gap-5 lg:grid-cols-[1.15fr_1fr]">
            <div className="flex min-w-0 flex-col items-center gap-3 self-start rounded-xl border border-line bg-inner p-5 lg:sticky lg:top-4 [background-image:radial-gradient(color-mix(in_srgb,currentColor_13%,transparent)_1px,transparent_1px)] [background-size:14px_14px]">
              <Canvas
                title={p.title}
                brand={p.brand_id}
                body={body}
                locked={locked}
                box={active && !fixed ? (active.rect ?? { x: 0, y: 0, w: 1, h: 1 }) : undefined}
                layers={editable ? steps : undefined}
                index={index}
                select={select}
                onMove={(rect) =>
                  update(
                    steps.map((l, i) => (i === index ? { ...l, rect } : l)),
                    "position-" + index,
                  )
                }
              />
              {editable && (
                <p className="rounded-md bg-surface px-2 py-1 text-center text-xs text-fg2">
                  {fixed
                    ? t("Unlock this layer to change its layout.")
                    : active
                      ? t("Drag to move. Use the corner to resize.")
                      : t("Select a layer on the design to edit it.")}
                  {active && (
                    <Button size="sm" kind="ghost" onClick={() => select(-1)}>
                      {t("Deselect")}
                    </Button>
                  )}
                </p>
              )}
            </div>
            <div className="flex min-w-0 flex-col gap-3">
              {names
                .filter((s) => s !== "photo")
                .map((s) => (
                  <Field key={s} label={slotWord(s)} optional={!tpl?.required.includes(s)}>
                    <Input
                      value={slots[s] ?? ""}
                      readOnly={!editable}
                      onChange={(e) =>
                        change({ ...body, slots: { ...slots, [s]: e.target.value } }, "slot-" + s)
                      }
                    />
                  </Field>
                ))}
              {names.includes("photo") && editable && (
                <Pick
                  label={slotWord("photo")}
                  one
                  chosen={slots.photo ? [slots.photo] : []}
                  onChange={(ids) => change({ ...body, slots: { ...slots, photo: ids[0] ?? "" } })}
                />
              )}
              {editable && (
                <Layers
                  locked={locked}
                  toggle={toggle}
                  slots={slots}
                  steps={steps}
                  index={index}
                  select={select}
                  update={update}
                  onImage={() => {
                    pick([]);
                    showPhotos(true);
                  }}
                />
              )}
            </div>
          </fieldset>
        </form>
        {proof && (
          <Dialog open onOpenChange={setProof} title={t("Design preview")}>
            <div className="flex justify-center rounded-xl bg-inner p-2">
              <Canvas title={p.title} body={body} brand={p.brand_id} presentation="proof" />
            </div>
          </Dialog>
        )}
        {canAdd && addPhoto && (
          <Dialog
            open
            onOpenChange={showPhotos}
            title={t("Add an image")}
            actions={
              <>
                <Button kind="ghost" onClick={() => showPhotos(false)}>
                  {t("Cancel")}
                </Button>
                <Button
                  kind="primary"
                  why={!picked.length && t("Choose a file first")}
                  onClick={() => {
                    update([
                      ...steps,
                      {
                        op: "image",
                        asset_id: picked[0],
                        fit: "contain",
                        rect: { x: 0.2, y: 0.2, w: 0.6, h: 0.6 },
                      },
                    ]);
                    select(steps.length);
                    showPhotos(false);
                  }}
                >
                  {t("Place image")}
                </Button>
              </>
            }
          >
            <Pick one library chosen={picked} onChange={pick} label={t("Pictures and designs")} />
          </Dialog>
        )}
      </Section>
      {can("content.variations") && <Variations p={p} dirty={dirty} />}
    </>
  );
}

/** Other versions of the same design with different headlines, each its own design. */
function Variations({ p, dirty }: { p: ContentProject; dirty: boolean }) {
  const doc = p.body as Doc;
  const quote = doc.template === "quote_card";
  const [sizes, choose] = useState<string[]>([]);
  const sizesAvailable = useOp("content.presets", {}, { topics: TOPICS });
  const [lines, setLines] = useState<string[]>([]);
  const [made, setMade] = useState<ContentProject[]>([]);
  const vary = useAction("content.variations", { quiet: true, onSuccess: (list) => setMade(list) });
  return (
    <Section title={quote ? t("Try other quotes") : t("Try other headlines")}>
      <div className="flex max-w-xl flex-col gap-3">
        <Lines
          label={quote ? t("Other quotes") : t("Other headlines")}
          hint={t("One per line. Each becomes its own design, with everything else the same.")}
          value={lines}
          onChange={setLines}
        />
        <details>
          <summary className="cursor-pointer">{t("Make copies in other sizes")}</summary>
          <div className="mt-2 grid grid-cols-2 gap-2">
            {sizesAvailable.data
              ?.filter((x) => x.media !== "video")
              .map((x) => (
                <label className="text-sm" key={x.id}>
                  <input
                    type="checkbox"
                    checked={sizes.includes(x.id)}
                    onChange={(e) =>
                      choose(e.target.checked ? [...sizes, x.id] : sizes.filter((v) => v !== x.id))
                    }
                  />{" "}
                  {x.title}
                </label>
              ))}
          </div>
        </details>
        {vary.error && <ErrorNote error={vary.error} />}
        <div>
          <Button
            busy={vary.isPending}
            why={
              dirty
                ? t("Save your edits first")
                : !lines.length && !sizes.length && t("Add a line or choose a size")
            }
            onClick={() =>
              vary.mutate({
                project_id: p.id,
                presets: sizes,
                variants: lines.length
                  ? lines.map((line) => ({ [quote ? "quote" : "headline"]: line }))
                  : [{}],
              })
            }
          >
            {t("Make them")}
          </Button>
        </div>
        {made.length > 0 && (
          <ul className="flex flex-col gap-1">
            {made.map((m) => (
              <li key={m.id}>
                <Button kind="ghost" size="sm" onClick={() => go(`/content/projects/${m.id}`)}>
                  {m.title}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Section>
  );
}
