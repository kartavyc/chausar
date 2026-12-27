import { SpokenText } from "@/features/chat/spoken-text";
import { ArrowLeft, ArrowRight, Copy, Plus, Trash2, Undo2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, Dialog, ErrorNote, Field, Select, confirm } from "@/kit";
import { go } from "@/shell/router";
import { Canvas } from "./canvas";
import { Pick, TOPICS } from "./common";
import { readDraft, useDraftId, writeDraft } from "./draft";
import { formats } from "./starts";

type Seed = {
  template: string;
  message: string;
  extra: string;
  photo: string;
  preset: string;
  brand: string;
};
type Slide = { id: string; template: string; headline: string; subline: string; photo: string; alt: string };
type Draft = { slides: Slide[]; preset: string; caption: string; brand: string; index: number };
const layouts = ["horizon", "orbit", "bloom", "announcement", "photo_headline"];
const sizes = ["instagram_portrait", "instagram_square", "linkedin_landscape"];

function fresh(seed: Seed): Draft {
  const template = layouts.includes(seed.template) ? seed.template : "horizon";
  return {
    slides: [
      {
        id: crypto.randomUUID(),
        template,
        headline: seed.message,
        subline: seed.extra,
        photo: seed.photo,
        alt: "",
      },
      {
        id: crypto.randomUUID(),
        template: template === "orbit" ? "bloom" : "orbit",
        headline: "",
        subline: "",
        photo: "",
        alt: "",
      },
    ],
    brand: seed.brand,
    preset: sizes.includes(seed.preset) ? seed.preset : sizes[0]!,
    caption: "",
    index: 0,
  };
}

function restore(key: string) {
  const saved = readDraft<Draft>(key);
  if (
    !saved ||
    !Array.isArray(saved.slides) ||
    saved.slides.length < 2 ||
    saved.slides.length > 10 ||
    !Number.isInteger(saved.index) ||
    !saved.slides[saved.index] ||
    typeof saved.caption !== "string" ||
    typeof saved.brand !== "string" ||
    !sizes.includes(saved.preset) ||
    !saved.slides.every(
      (s) =>
        s &&
        layouts.includes(s.template) &&
        [s.id, s.headline, s.subline, s.alt, s.photo].every((v) => typeof v === "string"),
    )
  )
    return null;
  return saved;
}

function Preview({
  slide: s,
  preset,
  brand,
  small,
}: {
  slide: Slide;
  preset: string;
  brand?: string;
  small?: boolean;
}) {
  if (s.template === "photo_headline" && !s.photo)
    return <span className="text-sm text-fg2">{t("Choose a photo first")}</span>;
  return (
    <Canvas
      presentation={small ? "sample" : "poster"}
      brand={brand}
      body={{
        template: s.template,
        preset,
        slots: {
          headline: s.headline.trim() || t("Headline"),
          subline: s.subline.trim(),
          ...(s.template === "photo_headline" ? { photo: s.photo } : {}),
        },
      }}
    />
  );
}

export function Carousel({ seed, close }: { seed: Seed; close: () => void }) {
  const id = useDraftId("carousel");
  return id ? <Editor key={id} draftKey={id} seed={seed} close={close} /> : null;
}

function Editor({ draftKey, seed, close }: { draftKey: string; seed: Seed; close: () => void }) {
  const [recovered] = useState(() => restore(draftKey));
  const [draft, set] = useState(() => recovered ?? fresh(seed));
  const [saved, record] = useState(true);
  const [history, remember] = useState<Draft[]>([]);
  const touched = useRef(!!recovered);
  const selected = useRef<HTMLButtonElement>(null);
  const { slides, preset, index, caption } = draft;
  const current = slides[index]!;
  const brands = useOp("content.brands", {}, { topics: TOPICS });
  const brand = draft.brand ? brands.data?.find((b) => b.id === draft.brand) : brands.data?.[0];
  const make = useAction("content.carousel_create", {
    quiet: true,
    onSuccess: ({ project }) => {
      touched.current = false;
      writeDraft(draftKey, null);
      close();
      go("/content/projects/" + project.id);
    },
  });
  useEffect(() => {
    if (!touched.current) return;
    const ok = writeDraft(draftKey, draft);
    if (ok !== saved) queueMicrotask(() => record(ok));
  }, [draft, draftKey, saved]);
  useEffect(() => {
    selected.current?.scrollIntoView({ inline: "nearest", block: "nearest" });
  }, [current.id, index]);

  function update(change: Partial<Draft>, structural = false) {
    if (structural) remember((h) => [...h.slice(-19), draft]);
    else if (history.length) remember([]);
    touched.current = true;
    set({ ...draft, ...change });
  }
  const patch = (change: Partial<Slide>) =>
    update({ slides: slides.map((s, i) => (i === index ? { ...s, ...change } : s)) });
  function move(to: number) {
    const next = slides.slice();
    next.splice(index, 1);
    next.splice(to, 0, current);
    update({ slides: next, index: to }, true);
  }
  function insert(duplicate: boolean) {
    const next = slides.slice();
    next.splice(index + 1, 0, {
      ...(duplicate
        ? { ...current, alt: "" }
        : { template: current.template, headline: "", subline: "", photo: "", alt: "" }),
      id: crypto.randomUUID(),
    });
    update({ slides: next, index: index + 1 }, true);
  }

  const bad = slides.findIndex(
    (s) =>
      !s.headline.trim() ||
      s.headline.trim().length > 120 ||
      s.subline.length > 240 ||
      (s.template === "photo_headline" && !s.photo),
  );
  const why =
    bad >= 0
      ? t("Check the headline and photo on slide {n}.", { n: bad + 1 })
      : brands.isPending || !!brands.error || (!!draft.brand && !brand)
        ? t("Check the brand kit before saving.")
        : false;
  const save = () =>
    make.mutate({
      title: slides[0]!.headline.trim(),
      preset,
      caption,
      brand_id: brand?.id ?? null,
      brand_version: brand?.version ?? null,
      slides: slides.map((s) => ({
        template: s.template,
        headline: s.headline.trim(),
        subline: s.subline,
        alt: s.alt,
        photo: s.template === "photo_headline" ? s.photo : null,
      })),
    });
  const discard = async () => {
    if (
      !(await confirm({
        title: t("Discard this carousel draft?"),
        about: t("The original post stays in Studio."),
        action: t("Discard"),
        danger: true,
      }))
    )
      return;
    touched.current = false;
    writeDraft(draftKey, null);
    close();
  };
  const disabled = make.isPending;
  return (
    <Dialog
      open
      title={t("Create a carousel")}
      width="lg"
      onOpenChange={(v) => !v && !disabled && close()}
      actions={
        <>
          <Button kind="ghost" disabled={disabled} onClick={() => void discard()}>
            {t("Discard")}
          </Button>
          <Button
            disabled={disabled}
            onClick={() => {
              if (writeDraft(draftKey, draft)) close();
              else record(false);
            }}
          >
            {t("Keep draft")}
          </Button>
          <Button kind="primary" busy={disabled} why={why} onClick={save}>
            {t("Save slides")}
          </Button>
        </>
      }
    >
      <fieldset disabled={disabled} className="min-w-0 space-y-4">
        <div className="flex items-center gap-2">
          <div
            className="flex min-w-0 flex-1 gap-1.5 overflow-x-auto p-1"
            role="group"
            aria-label={t("Slides")}
          >
            {slides.map((s, i) => (
              <button
                key={s.id}
                ref={i === index ? selected : undefined}
                type="button"
                aria-pressed={i === index}
                aria-label={t("Slide {n}", { n: i + 1 })}
                onClick={() => set({ ...draft, index: i })}
                className="relative flex h-17 w-15 shrink-0 items-center justify-center overflow-hidden rounded-md bg-inner p-1 text-xs aria-pressed:ring-2 aria-pressed:ring-focus"
              >
                {s.headline.trim() && (s.template !== "photo_headline" || s.photo) ? (
                  <Preview slide={s} preset={preset} brand={brand?.id} small />
                ) : (
                  <span className="h-1/2 w-2/3 rounded-sm border border-dashed border-field" />
                )}
                <span className="absolute bottom-0.5 left-0.5 rounded-sm bg-surface px-1 font-medium text-fg shadow-xs">
                  {i + 1}
                </span>
              </button>
            ))}
          </div>
          <Button icon={Plus} size="sm" disabled={slides.length === 10} onClick={() => insert(false)}>
            {t("Add slide")}
          </Button>
        </div>
        <div className="grid min-w-0 gap-4 sm:grid-cols-2">
          <div className="flex min-w-0 flex-col gap-2">
            <div
              key={current.id + "-" + brand?.version}
              className="flex h-52 items-center justify-center rounded-xl bg-inner p-3 [--poster-height:11.5rem] sm:h-80 sm:[--poster-height:18rem]"
            >
              <Preview slide={current} preset={preset} brand={brand?.id} />
            </div>
            <div
              role="group"
              aria-label={t("Slide order")}
              className="flex flex-wrap items-center justify-center gap-1"
            >
              <IconButton
                size="sm"
                kind="ghost"
                icon={ArrowLeft}
                label={t("Move slide left")}
                disabled={!index}
                onClick={() => move(index - 1)}
              />
              <span className="nums text-sm" aria-live="polite">
                {t("Move {n} of {total}", { n: index + 1, total: slides.length })}
              </span>
              <IconButton
                size="sm"
                kind="ghost"
                icon={ArrowRight}
                label={t("Move slide right")}
                disabled={index === slides.length - 1}
                onClick={() => move(index + 1)}
              />
              <IconButton
                size="sm"
                kind="ghost"
                icon={Copy}
                label={t("Duplicate slide")}
                disabled={slides.length === 10}
                onClick={() => insert(true)}
              />
              <IconButton
                size="sm"
                kind="ghost"
                icon={Trash2}
                label={t("Remove slide")}
                disabled={slides.length === 2}
                onClick={() =>
                  update(
                    {
                      slides: slides.filter((_, i) => i !== index),
                      index: Math.min(slides.length - 2, index),
                    },
                    true,
                  )
                }
              />
              <IconButton
                size="sm"
                kind="ghost"
                icon={Undo2}
                label={t("Undo slide change")}
                disabled={!history.length}
                onClick={() => {
                  set(history.at(-1)!);
                  remember(history.slice(0, -1));
                }}
              />
            </div>
          </div>
          <div className="min-w-0 space-y-3">
            <div className="grid grid-cols-2 gap-2">
              <Field label={t("Size for all slides")}>
                <Select
                  value={preset}
                  onChange={(v) => update({ preset: v })}
                  options={formats().filter((f) => sizes.includes(f.value))}
                />
              </Field>
              <Field label={t("This slide’s style")}>
                <Select
                  value={current.template}
                  onChange={(v) => patch({ template: v })}
                  options={[
                    { value: "horizon", label: t("Horizon") },
                    { value: "orbit", label: t("Orbit") },
                    { value: "bloom", label: t("Bloom") },
                    { value: "announcement", label: t("Classic") },
                    { value: "photo_headline", label: t("Photo") },
                  ]}
                />
              </Field>
            </div>
            {current.template === "photo_headline" && (
              <Pick
                label={t("Photo")}
                one
                chosen={current.photo ? [current.photo] : []}
                onChange={(ids) => patch({ photo: ids[0] ?? "" })}
              />
            )}
            <Field label={t("Slide headline")}>
              <SpokenText
                single
                maxLength={120}
                value={current.headline}
                write={(headline) => patch({ headline })}
              />
            </Field>
            <Field label={t("Line under it")} optional>
              <SpokenText
                single
                maxLength={240}
                value={current.subline}
                write={(subline) => patch({ subline })}
              />
            </Field>
            {(current.headline.length > 55 || current.subline.length > 95) && (
              <p className="text-sm text-fg2">{t("Check the preview for cut-off text.")}</p>
            )}
            <Field
              label={t("Image description")}
              optional
              hint={current.alt ? t("Match this description to the final artwork.") : undefined}
            >
              <SpokenText rows={2} maxLength={500} value={current.alt} write={(alt) => patch({ alt })} />
            </Field>
            {!!brands.data?.length && (
              <Field label={t("Brand kit")}>
                <Select
                  value={brand?.id ?? ""}
                  onChange={(v) => update({ brand: v })}
                  options={brands.data.map((b) => ({ value: b.id, label: b.kit.name || t("Brand kit") }))}
                />
              </Field>
            )}
          </div>
        </div>
        <Field label={t("Shared caption")} optional>
          <SpokenText rows={2} maxLength={2200} value={caption} write={(caption) => update({ caption })} />
        </Field>
        <p className="text-sm text-fg2" role="status">
          {saved
            ? t("Draft kept in this tab. Save for review and download. Nothing is posted.")
            : t("This tab could not keep the draft. Save before closing.")}
        </p>
        {brands.error && <ErrorNote error={brands.error} onRetry={() => void brands.refetch()} />}
        {make.error && <ErrorNote error={make.error} />}
      </fieldset>
    </Dialog>
  );
}
