/** Start a design from a template: choose it, the size, the brand, and fill its words and photo. */
import { useState, type RefObject } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Field, Input, Select, nice } from "@/kit";
import { go } from "@/shell/router";
import { Canvas } from "./canvas";
import { Pick, TOPICS } from "./common";

/** Names of the slots templates use, in plain words. */
export const SLOT: Record<string, string> = {
  headline: "Headline",
  subline: "Line under it",
  cta: "What to do next",
  photo: "Photo",
  price: "Price",
  quote: "Quote",
  author: "Who said it",
  name: "Who said it",
  title: "Title",
  date: "Date",
  details: "Details",
  offer: "Offer",
  badge: "Badge",
  location: "Place",
};
export const slotWord = (s: string) => (SLOT[s] ? t(SLOT[s]) : nice(s));

export function DesignForm({
  initial,
  parent,
  onClose,
  returnTo,
}: {
  initial?: { brand?: string; preset?: string; template: string; slots: Record<string, string> };
  parent?: string;
  onClose: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const templates = useOp("content.templates", {}, { topics: TOPICS });
  const presets = useOp("content.presets", {}, { topics: TOPICS });
  const brands = useOp("content.brands", {}, { topics: TOPICS });
  const [template, setTemplate] = useState(initial?.template ?? "");
  const [preset, setPreset] = useState(initial?.preset ?? "instagram_portrait");
  const [brand, setBrand] = useState(initial?.brand ?? "");
  const [title, setTitle] = useState("");
  const [slots, setSlots] = useState<Record<string, string>>(initial?.slots ?? {});
  const tpl = templates.data?.find((x) => x.id === (template || templates.data?.[0]?.id));
  const make = useAction("content.design_from_template", {
    quiet: true,
    onSuccess: (p) => {
      onClose();
      go(`/content/projects/${p.id}`);
    },
  });
  const missing = tpl?.required.filter((s) => !slots[s]?.trim()) ?? [];
  const brandId = brand || brands.data?.[0]?.id || "";
  return (
    <Dialog
      returnTo={returnTo}
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("New design")}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={make.isPending}
            why={
              !tpl
                ? t("Choose a template first")
                : missing.length > 0 && t("Fill in {what} first", { what: missing.map(slotWord).join(", ") })
            }
            onClick={() =>
              tpl &&
              make.mutate({
                template: tpl.id,
                preset,
                slots: Object.fromEntries(
                  Object.entries(slots).filter(([k, v]) => tpl.slots.includes(k) && v.trim()),
                ),
                brand_id: brandId || null,
                title: title.trim() || null,
                parent_id: parent ?? null,
              })
            }
          >
            {t("Make the design")}
          </Button>
        </>
      }
    >
      {tpl && missing.length === 0 && (
        <div className="mb-4 flex justify-center rounded-xl bg-inner p-3">
          <div className="flex max-w-40 justify-center">
            <Canvas brand={brandId || null} body={{ template: tpl.id, preset, slots }} />
          </div>
        </div>
      )}
      <div className="flex flex-col gap-4">
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("Template")}>
            <Select
              value={tpl?.id ?? ""}
              onChange={setTemplate}
              options={(templates.data ?? []).map((x) => ({ value: x.id, label: said(x.title) }))}
            />
          </Field>
          <Field label={t("Size")}>
            <Select
              value={preset}
              onChange={setPreset}
              options={(presets.data ?? [])
                .filter((p) => p.media !== "video")
                .map((p) => ({ value: p.id, label: `${p.title} · ${p.width} × ${p.height}` }))}
            />
          </Field>
        </div>
        {tpl && <p className="text-sm text-fg2">{said(tpl.description)}</p>}
        {(brands.data?.length ?? 0) > 0 && (
          <Field label={t("Brand kit")}>
            <Select
              value={brandId}
              onChange={setBrand}
              options={(brands.data ?? []).map((b) => ({ value: b.id, label: b.kit.name ?? b.id }))}
            />
          </Field>
        )}
        <Field label={t("Name")} optional>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        {tpl?.slots
          .filter((s) => s !== "photo")
          .map((s) => (
            <Field key={s} label={slotWord(s)} optional={!tpl.required.includes(s)}>
              <Input value={slots[s] ?? ""} onChange={(e) => setSlots({ ...slots, [s]: e.target.value })} />
            </Field>
          ))}
        {tpl?.slots.includes("photo") && (
          <Pick
            label={slotWord("photo")}
            one
            chosen={slots.photo ? [slots.photo] : []}
            onChange={(ids) => setSlots({ ...slots, photo: ids[0] ?? "" })}
          />
        )}
        {make.error && <ErrorNote error={make.error} />}
      </div>
    </Dialog>
  );
}
