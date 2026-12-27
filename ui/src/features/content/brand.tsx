/**
 * The brand kit: name, logos, colours, fonts, how it sounds, and what an ad must or must not say.
 * Designs, campaigns and captions use it. Saving an older version than the one stored is refused,
 * so two people do not overwrite each other.
 */
import { useState } from "react";
import type { Brand, BrandColour, BrandKit } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Select,
  Textarea,
  toast,
} from "@/kit";
import { useCan } from "@/shell/role";
import { Lines, Pick, ThumbOf, TOPICS } from "./common";

const ROLES = ["primary", "secondary", "accent", "background", "text"] as const;
const ROLE: Record<(typeof ROLES)[number], string> = {
  primary: "Main colour",
  secondary: "Second colour",
  accent: "Accent",
  background: "Background",
  text: "Text",
};

export function Brands() {
  const can = useCan();
  const q = useOp("content.brands", {}, { topics: TOPICS });
  const [open, setOpen] = useState<string | null>(null);
  if (open !== null)
    return <Editor brand={q.data?.find((b) => b.id === open)} onClose={() => setOpen(null)} />;
  return (
    <Section
      title={t("Brand kits")}
      aside={
        can("content.brand_save") && (
          <Button size="sm" onClick={() => setOpen("")}>
            {t("New brand kit")}
          </Button>
        )
      }
    >
      <Load
        query={q}
        empty={
          <Empty title={t("No brand kit yet")}>
            {t("A brand kit keeps your logo, colours and voice, so every design and caption uses them.")}
          </Empty>
        }
      >
        {(list) => (
          <List>
            {list.map((b) => (
              <Row
                key={b.id}
                lead={b.kit.logos?.[0]?.asset_id ? <ThumbOf id={b.kit.logos[0].asset_id} small /> : undefined}
                title={b.kit.name ?? t("Brand kit")}
                sub={[b.kit.tagline, b.kit.handle, b.kit.website].filter(Boolean).join(" · ")}
                meta={
                  <span className="flex gap-1" aria-hidden>
                    {(b.kit.colours ?? []).slice(0, 5).map((c) => (
                      <span
                        key={c.name}
                        className="size-4 rounded-sm border border-line"
                        style={{ background: c.hex }}
                      />
                    ))}
                  </span>
                }
                onOpen={() => setOpen(b.id)}
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

function Editor({ brand, onClose }: { brand?: Brand; onClose: () => void }) {
  const can = useCan();
  const k = brand?.kit ?? {};
  const [kit, setKit] = useState<BrandKit>({
    name: k.name ?? "",
    tagline: k.tagline ?? "",
    website: k.website ?? "",
    handle: k.handle ?? "",
    voice: k.voice ?? "",
    dos: k.dos ?? [],
    donts: k.donts ?? [],
    disclaimers: k.disclaimers ?? [],
    colours: k.colours ?? [],
    fonts: k.fonts ?? [],
    logos: k.logos ?? [],
  });
  const set = <K extends keyof BrandKit>(key: K, v: BrandKit[K]) => setKit((x) => ({ ...x, [key]: v }));
  const save = useAction("content.brand_save", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Brand kit saved"), tone: "done" });
      onClose();
    },
  });
  const mine = can("content.brand_save");
  const colour = (i: number, c: Partial<BrandColour>) =>
    set(
      "colours",
      (kit.colours ?? []).map((x, j) => (j === i ? { ...x, ...c } : x)),
    );
  const heading = kit.fonts?.find((f) => f.role === "heading")?.family ?? "";
  const body = kit.fonts?.find((f) => f.role === "body")?.family ?? "";
  const font = (role: "heading" | "body", family: string) =>
    set("fonts", [
      ...(kit.fonts ?? []).filter((f) => f.role !== role),
      ...(family.trim() ? [{ role, family: family.trim() }] : []),
    ]);
  return (
    <form
      className="flex max-w-2xl flex-col gap-4"
      aria-label={t("Brand kit")}
      onSubmit={(e) => {
        e.preventDefault();
        if (kit.name?.trim()) save.mutate({ id: brand?.id ?? null, version: brand?.version ?? null, kit });
      }}
    >
      <h2 className="text-lg font-semibold">{brand ? kit.name : t("New brand kit")}</h2>
      {!mine && <p className="text-fg2">{t("Only people who may change brand kits can save this.")}</p>}
      <Field label={t("Name")}>
        <Input value={kit.name ?? ""} onChange={(e) => set("name", e.target.value)} />
      </Field>
      <Field label={t("Tagline")} optional>
        <Input value={kit.tagline ?? ""} onChange={(e) => set("tagline", e.target.value)} />
      </Field>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label={t("Website")} optional>
          <Input value={kit.website ?? ""} onChange={(e) => set("website", e.target.value)} />
        </Field>
        <Field label={t("Social handle")} optional hint={t("Such as @mehta.homes")}>
          <Input value={kit.handle ?? ""} onChange={(e) => set("handle", e.target.value)} />
        </Field>
      </div>
      <Pick
        label={t("Logo")}
        one
        chosen={(kit.logos ?? []).filter((l) => l.name === "primary" && l.asset_id).map((l) => l.asset_id!)}
        onChange={(ids) =>
          set("logos", [
            ...(kit.logos ?? []).filter((l) => l.name !== "primary"),
            ...ids.map((asset_id) => ({ name: "primary", asset_id })),
          ])
        }
      />
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1 text-sm font-medium">{t("Colours")}</legend>
        {(kit.colours ?? []).map((c, i) => (
          <div key={i} className="flex flex-wrap items-end gap-2">
            <Field label={t("Colour {n}", { n: i + 1 })}>
              <Input
                type="color"
                className="h-9 w-14 p-1"
                value={c.hex ?? "#000000"}
                onChange={(e) => colour(i, { hex: e.target.value })}
              />
            </Field>
            <Field label={t("Name")}>
              <Input
                className="w-36"
                value={c.name ?? ""}
                onChange={(e) => colour(i, { name: e.target.value })}
              />
            </Field>
            <Field label={t("Used for")}>
              <Select
                value={c.role ?? "primary"}
                onChange={(v) => colour(i, { role: v })}
                options={ROLES.map((r) => ({ value: r, label: t(ROLE[r]) }))}
              />
            </Field>
            <Button
              size="sm"
              kind="ghost"
              onClick={() =>
                set(
                  "colours",
                  (kit.colours ?? []).filter((_, j) => j !== i),
                )
              }
            >
              {t("Remove")}
            </Button>
          </div>
        ))}
        <div>
          <Button
            size="sm"
            onClick={() =>
              set("colours", [
                ...(kit.colours ?? []),
                {
                  name: t("Colour {n}", { n: (kit.colours?.length ?? 0) + 1 }),
                  hex: "#1f6f4a",
                  role: "primary",
                },
              ])
            }
          >
            {t("Add a colour")}
          </Button>
        </div>
      </fieldset>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label={t("Font for headings")} optional>
          <Input value={heading} onChange={(e) => font("heading", e.target.value)} />
        </Field>
        <Field label={t("Font for text")} optional>
          <Input value={body} onChange={(e) => font("body", e.target.value)} />
        </Field>
      </div>
      <Field label={t("How it sounds")} optional hint={t("Used when captions and scripts are written.")}>
        <Textarea value={kit.voice ?? ""} onChange={(e) => set("voice", e.target.value)} />
      </Field>
      <Lines label={t("Always")} value={kit.dos ?? []} onChange={(v) => set("dos", v)} />
      <Lines label={t("Never")} value={kit.donts ?? []} onChange={(v) => set("donts", v)} />
      <Lines
        label={t("Lines every ad must carry")}
        hint={t("Such as a registration number. One per line.")}
        value={kit.disclaimers ?? []}
        onChange={(v) => set("disclaimers", v)}
      />
      {save.error && <ErrorNote error={save.error} />}
      <div className="flex gap-2">
        {mine && (
          <Button
            type="submit"
            kind="primary"
            busy={save.isPending}
            why={!kit.name?.trim() && t("Give it a name first")}
          >
            {t("Save the brand kit")}
          </Button>
        )}
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}
