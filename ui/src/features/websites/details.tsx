/**
 * The record the site is made from: the business, the listings with their registrations, the
 * design, and where the enquiry form sends. Figures come from here and nowhere else.
 */
import { useState } from "react";
import type { Listing, SiteView, SiteStyle } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Choices, Facts, Field, Input, List, Section, Switch, Tag, money } from "@/kit";
import { useCan } from "@/shell/role";
import { type Held, STYLES, listingName } from "./types";

export function Details({ v }: { v: SiteView }) {
  const b = v.site.body.business ?? {};
  const reg = b.agent_registration;
  const held = new Map((v.held as Held[]).map((h) => [h.id, h.why]));
  return (
    <>
      <Section title={t("The business")}>
        <Facts
          rows={[
            [t("Name"), b.name],
            [t("Phone"), b.phone],
            [t("WhatsApp"), b.whatsapp],
            [t("Email"), b.email],
            [t("Office"), [b.office, b.city, b.state].filter(Boolean).join(", ")],
            [t("Agent registration"), reg?.number && `${reg.number} (${reg.authority ?? ""})`],
            [t("Where it will live"), v.site.body.domain],
          ]}
        />
      </Section>
      <Section title={t("Listings")} aside={String((v.site.body.listings ?? []).length)}>
        {(v.site.body.listings ?? []).length === 0 ? (
          <p className="text-fg2">
            {t("No listings in the record yet. Ask Chausar in chat to add them from the client's list.")}
          </p>
        ) : (
          <List>
            {(v.site.body.listings ?? []).map((l) => (
              <ListingFacts key={l.id} l={l} held={held.get(l.id ?? "")} />
            ))}
          </List>
        )}
      </Section>
      <DesignChoice v={v} />
      <Form v={v} />
    </>
  );
}

function ListingFacts({ l, held }: { l: Listing; held?: Held["why"] }) {
  const r = l.registration;
  return (
    <li className="border-b border-line py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="min-w-0 flex-1 font-medium">{listingName(l)}</h3>
        {held && (
          <Tag>
            {held === "not_checked" ? t("Held back: not looked up yet") : t("Held back: no RERA number")}
          </Tag>
        )}
      </div>
      <p className="nums mt-1 text-fg2">
        {[
          l.price && money(l.price),
          l.carpet_sqft && t("{n} sq ft carpet", { n: l.carpet_sqft }),
          r?.number && `${r.authority ?? "RERA"} ${r.number}`,
          r?.checked_on && t("looked up {day}", { day: r.checked_on }),
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
    </li>
  );
}

function DesignChoice({ v }: { v: SiteView }) {
  const can = useCan();
  const save = useAction("sites.save", { quiet: true });
  const d = v.site.body.design ?? {};
  const [style, setStyle] = useState<SiteStyle>(d.style ?? "plain");
  const [brand, setBrand] = useState(d.brand ?? "#1F5C4A");
  const changed =
    style !== (d.style ?? "plain") || brand.toLowerCase() !== (d.brand ?? "#1F5C4A").toLowerCase();
  const may = can("sites.save");
  return (
    <Section title={t("Design")}>
      <form
        aria-label={t("Design")}
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate({
            site_id: v.site.id,
            title: v.site.title,
            body: { ...v.site.body, design: { style, brand } },
          });
        }}
      >
        <Choices
          label={t("Look")}
          value={style}
          onChange={setStyle}
          options={STYLES.map((s) => ({
            value: s.value,
            label: t(s.name),
            hint: t(s.about),
            disabled: !may,
          }))}
        />
        <Field
          label={t("Brand colour")}
          hint={t("Made darker or lighter where needed, so text on it is easy to read.")}
        >
          <Input
            type="color"
            value={brand}
            disabled={!may}
            onChange={(e) => setBrand(e.target.value)}
            className="h-10 w-20 p-1"
          />
        </Field>
        {may && (
          <Button
            type="submit"
            className="self-start"
            busy={save.isPending}
            why={!changed && t("Nothing changed yet.")}
          >
            {t("Save the design")}
          </Button>
        )}
      </form>
    </Section>
  );
}

function Form({ v }: { v: SiteView }) {
  const can = useCan();
  const set = useAction("sites.form", { quiet: true });
  const mode = v.site.body.form?.mode ?? "chausar";
  return (
    <Section title={t("Enquiry form")}>
      {mode === "links_only" ? (
        <p className="text-fg2">{t("No form: visitors call or send a WhatsApp message.")}</p>
      ) : (
        <>
          <p className="mb-3 text-fg2">
            {v.form_action
              ? t("Sends to {address}", { address: v.form_action })
              : t("This Chausar has no public address yet, so the form cannot reach it.")}
          </p>
          {!v.form_action && mode === "chausar" && can("sites.form_address") && <Address />}
          {mode === "chausar" && can("sites.form") && (
            <Switch
              label={t("Receive enquiries")}
              hint={t(
                "{n} received so far. What visitors write is kept as their words, never as instructions.",
                {
                  n: v.enquiries,
                },
              )}
              checked={v.site.form_on}
              onChange={(on) => set.mutate({ site_id: v.site.id, on })}
            />
          )}
        </>
      )}
    </Section>
  );
}

/** Where visitors reach this Chausar. Getting one (a tunnel or a server) is the owner's to arrange. */
function Address() {
  const set = useAction("sites.form_address", { quiet: true });
  const [a, setA] = useState("");
  return (
    <form
      aria-label={t("Public address")}
      className="mb-4 flex flex-wrap items-end gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        set.mutate({ address: a.trim() });
      }}
    >
      <Field
        label={t("Public address of this Chausar")}
        hint={t(
          "The https address where visitors reach this Chausar. Every site whose form sends here uses it.",
        )}
        error={set.error?.message}
        className="min-w-0 flex-1 basis-64"
      >
        <Input value={a} onChange={(e) => setA(e.target.value)} placeholder="https://" inputMode="url" />
      </Field>
      <Button type="submit" busy={set.isPending} why={!a.trim() && t("Give the address first.")}>
        {t("Save")}
      </Button>
    </form>
  );
}
