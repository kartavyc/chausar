/** Every website being made in this workspace, and making a new one from the client's details. */
import { Globe } from "lucide-react";
import { useState } from "react";
import type { SiteStyle } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Checkbox,
  Choices,
  Dialog,
  Empty,
  Field,
  Input,
  List,
  Load,
  Page,
  Row,
  StateLabel,
  when,
} from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { STYLES, type SiteRow, TOPICS, stageWords, styleName } from "./types";

export default function WebsitesScreen() {
  const can = useCan();
  const q = useOp("sites.list", {}, { topics: TOPICS });
  const [making, setMaking] = useState(false);
  const make = can("sites.save") && (
    <Button kind="primary" onClick={() => setMaking(true)}>
      {t("New website")}
    </Button>
  );
  return (
    <Page title={t("Websites")} actions={make}>
      <Load
        query={q}
        isEmpty={(v) => v.length === 0}
        empty={
          <Empty icon={Globe} title={t("No websites yet")} action={make}>
            {t(
              "A website is made from the client's details, listings and words you approve. It is checked before you hand it over as a folder.",
            )}
          </Empty>
        }
      >
        {(v) => (
          <List>
            {(v as SiteRow[]).map((s) => (
              <Row
                key={s.id}
                to={`/websites/${s.id}`}
                title={s.title}
                sub={`${styleName(s.style)} · ${tn(s.listings, "1 listing", "{n} listings")}`}
                meta={
                  <span className="flex items-center gap-3">
                    <span className="text-mute">
                      {s.latest ? t("Version {n}", { n: s.latest.n }) : t("Not built yet")}
                    </span>
                    <StateLabel state={s.state} words={stageWords} />
                    <span className="text-mute">{when(s.updated_at)}</span>
                  </span>
                }
                stack
              />
            ))}
          </List>
        )}
      </Load>
      {making && <NewSite onClose={() => setMaking(false)} />}
    </Page>
  );
}

/** The client's business as the site will show it. Listings, pictures and words come after. */
function NewSite({ onClose }: { onClose: () => void }) {
  const save = useAction("sites.save", { onSuccess: (v) => go(`/websites/${v.site.id}`) });
  const [f, setF] = useState({ name: "", phone: "", email: "", office: "", city: "", state: "", domain: "" });
  const [hindi, setHindi] = useState(true);
  const [style, setStyle] = useState<SiteStyle>("plain");
  const [brand, setBrand] = useState("#1F5C4A");
  const set = (k: keyof typeof f) => (e: { target: { value: string } }) =>
    setF({ ...f, [k]: e.target.value });
  const ready = f.name.trim() && f.phone.trim() && f.city.trim();
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("New website")}
      about={t(
        "The details the site shows about the business. You can add listings, pictures and words next.",
      )}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            type="submit"
            form="new-site"
            busy={save.isPending}
            why={!ready && t("Give the business name, phone and city.")}
          >
            {t("Make the website")}
          </Button>
        </>
      }
    >
      <form
        id="new-site"
        aria-label={t("New website")}
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (!ready) return;
          save.mutate({
            title: f.name.trim(),
            body: {
              business: {
                name: f.name.trim(),
                phone: f.phone.trim(),
                whatsapp: f.phone.trim(),
                email: f.email.trim() || null,
                office: f.office.trim(),
                city: f.city.trim(),
                state: f.state.trim(),
              },
              languages: hindi ? ["en", "hi"] : ["en"],
              design: { style, brand },
              home: ["hero", "featured", "about", "contact"],
              listings: [],
              claims: [],
              form: { mode: "chausar", asks: ["budget", "visit"] },
              domain: f.domain.trim() || null,
            },
          });
        }}
      >
        <Field label={t("Business name")}>
          <Input value={f.name} onChange={set("name")} required />
        </Field>
        <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
          <Field label={t("Phone")} hint={t("With the country code, like +91 98220 12345.")}>
            <Input value={f.phone} onChange={set("phone")} inputMode="tel" required />
          </Field>
          <Field label={t("Email")} optional>
            <Input value={f.email} onChange={set("email")} type="email" />
          </Field>
          <Field label={t("Office area")} hint={t("Where people find the office, like Baner, Pune.")}>
            <Input value={f.office} onChange={set("office")} />
          </Field>
          <Field label={t("City")}>
            <Input value={f.city} onChange={set("city")} required />
          </Field>
          <Field label={t("State or region")} optional>
            <Input value={f.state} onChange={set("state")} />
          </Field>
          <Field label={t("Where it will live")} optional hint={t("The domain alone, like www.example.in.")}>
            <Input value={f.domain} onChange={set("domain")} />
          </Field>
        </div>
        <Checkbox checked={hindi} onChange={setHindi} label={t("Also in Hindi")} />
        <Choices
          label={t("Design")}
          value={style}
          onChange={setStyle}
          options={STYLES.map((s) => ({ value: s.value, label: t(s.name), hint: t(s.about) }))}
        />
        <Field
          label={t("Brand colour")}
          hint={t("Made darker or lighter where needed, so text on it is easy to read.")}
        >
          <Input
            type="color"
            value={brand}
            onChange={(e) => setBrand(e.target.value)}
            className="h-10 w-20 p-1"
          />
        </Field>
      </form>
    </Dialog>
  );
}
