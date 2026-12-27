/**
 * Every place on the site that has words, in each language: what is approved, what waits for a
 * person, what is missing. A build uses approved words only. Words you write here are yours, so
 * saving them approves them.
 */
import { useState } from "react";
import type { Lang, SiteView, SiteText } from "@/contracts";
import { useAction } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, List, Section, StateLabel, type StateWords, Tag, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { langName, textName, whoWrote } from "./types";

const textWords: StateWords = {
  approved: ["done", "Approved"],
  proposed: ["needs", "Waiting for you"],
  rejected: ["quiet", "Turned down"],
  missing: ["trouble", "Missing"],
};

type Place = { key: string; lang: Lang; text?: SiteText; needed: boolean };

export function Words({ v }: { v: SiteView }) {
  const can = useCan();
  const decide = useAction("sites.texts_decide", { quiet: true });
  const langs: Lang[] = v.site.body.languages?.length ? v.site.body.languages : ["en"];
  const find = (key: string, lang: Lang) => v.texts.find((x) => x.key === key && x.lang === lang);
  const places = (keys: string[], needed: boolean): Place[] =>
    keys.flatMap((key) => langs.map((lang) => ({ key, lang, text: find(key, lang), needed })));
  const needed = places(v.required, true);
  const optional = places(v.optional, false);
  const waiting = v.texts.filter((x) => x.state === "proposed");
  const missing = needed.filter((p) => !p.text).length;
  // Once every needed text is approved, one line says so and the list opens on request.
  const settled = needed.every((p) => p.text?.state === "approved");
  const [open, setOpen] = useState(false);
  return (
    <>
      {(waiting.length > 0 || missing > 0) && (
        <p className="mb-4 text-fg2">
          {t("{w} waiting for you, {m} missing. Only approved words go on the site.", {
            w: waiting.length,
            m: missing,
          })}
        </p>
      )}
      {waiting.length > 1 && can("sites.texts_decide") && (
        <Button
          className="mb-6"
          busy={decide.isPending}
          onClick={() =>
            decide.mutate(
              { site_id: v.site.id, ids: waiting.map((x) => x.id), approve: true },
              {
                onSuccess: () =>
                  toast({ about_key: `site:${v.site.id}`, title: t("{n} approved", { n: waiting.length }) }),
              },
            )
          }
        >
          {t("Approve all {n} waiting", { n: waiting.length })}
        </Button>
      )}
      <Section title={t("Needed")}>
        {settled && !open ? (
          <p className="flex flex-wrap items-center gap-2 text-fg2">
            {tn(needed.length, "The one needed text is approved.", "All {n} needed texts are approved.")}
            <Button size="sm" kind="ghost" onClick={() => setOpen(true)}>
              {t("Show them")}
            </Button>
          </p>
        ) : (
          <List>
            {needed.map((p) => (
              <Words1 key={`${p.key}.${p.lang}`} v={v} p={p} />
            ))}
          </List>
        )}
      </Section>
      {optional.length > 0 && (
        <Section title={t("If you want them")}>
          <p className="mb-2 text-sm text-mute">{t("Left out of the site until they are approved.")}</p>
          <List>
            {optional.map((p) => (
              <Words1 key={`${p.key}.${p.lang}`} v={v} p={p} />
            ))}
          </List>
        </Section>
      )}
    </>
  );
}

function Words1({ v, p }: { v: SiteView; p: Place }) {
  const can = useCan();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(p.text?.text ?? "");
  const decide = useAction("sites.texts_decide", { quiet: true });
  const propose = useAction("sites.texts_propose", { quiet: true });
  const state = p.text?.state ?? (p.needed ? "missing" : null);
  const name = textName(p.key, v.site.body);
  const may = can("sites.texts_propose") && can("sites.texts_decide");
  async function save() {
    const words = draft.trim();
    if (!words) return;
    const out = await propose.mutateAsync({
      site_id: v.site.id,
      texts: [{ key: p.key, lang: p.lang, text: words }],
    });
    const mine = out.texts.find((x) => x.key === p.key && x.lang === p.lang);
    if (mine && mine.state !== "approved")
      await decide.mutateAsync({ site_id: v.site.id, ids: [mine.id], approve: true });
    setEditing(false);
    toast({ about_key: `site:${v.site.id}`, title: t("Saved and approved") });
  }
  return (
    <li className="border-b border-line py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="min-w-0 flex-1 font-medium">{name}</h3>
        <Tag>{langName(p.lang)}</Tag>
        {state && <StateLabel state={state} words={textWords} />}
      </div>
      {editing ? (
        <form
          className="mt-2 flex flex-col gap-2"
          aria-label={t("Words for {place}", { place: name })}
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <Textarea
            aria-label={t("{place}, in {lang}", { place: name, lang: langName(p.lang) })}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            lang={p.lang}
            maxLength={4000}
            rows={p.key.endsWith(".body") ? 6 : 3}
            autoFocus
          />
          <div className="flex gap-2">
            <Button
              type="submit"
              kind="primary"
              size="sm"
              busy={propose.isPending || decide.isPending}
              why={!draft.trim() && t("Write something first.")}
            >
              {t("Save and approve")}
            </Button>
            <Button size="sm" onClick={() => setEditing(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </form>
      ) : (
        <>
          {p.text ? (
            <p lang={p.lang} className="mt-1 whitespace-pre-line text-fg2">
              {p.text.text}
            </p>
          ) : (
            <p className="mt-1 text-sm text-mute">{t("Nothing written yet.")}</p>
          )}
          <div className="mt-2 flex flex-wrap items-center gap-2">
            {p.text && <span className="mr-auto text-sm text-mute">{whoWrote(p.text.by)}</span>}
            {may && p.text?.state === "proposed" && (
              <>
                <Button
                  size="sm"
                  busy={decide.isPending}
                  onClick={() => decide.mutate({ site_id: v.site.id, ids: [p.text!.id], approve: true })}
                >
                  {t("Approve")}
                </Button>
                <Button
                  size="sm"
                  kind="ghost"
                  onClick={() => decide.mutate({ site_id: v.site.id, ids: [p.text!.id], approve: false })}
                >
                  {t("Turn down")}
                </Button>
              </>
            )}
            {may && (
              <Button
                size="sm"
                kind="ghost"
                onClick={() => {
                  setDraft(p.text?.text ?? "");
                  setEditing(true);
                }}
              >
                {p.text ? t("Change") : t("Write it")}
              </Button>
            )}
          </div>
        </>
      )}
    </li>
  );
}
