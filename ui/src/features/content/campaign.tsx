import { SpokenText } from "@/features/chat/spoken-text";
/**
 * A campaign: its brief, the plan an agent drafts from it, the storyboard, the pieces with their
 * dates and review states, making them, and the pack. The pack is a zip in the library; nothing is
 * posted anywhere.
 */
import { useState, type RefObject } from "react";
import type { Brand, ContentProject } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Select, Section } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { day, Lines, Pick, Thumb, ThumbOf, TOPICS } from "./common";
import { Storyboard, type Shot } from "./storyboard";
import { CarouselSummary, type CarouselCopy } from "./carousel-summary";
import { CampaignPieces } from "./campaign-pieces";

type Brief = {
  goal?: string;
  audience?: string;
  offer?: string | null;
  channels?: string[];
  tone?: string | null;
  start?: string | null;
  end?: string | null;
  asset_ids?: string[];
  must_say?: string[];
};
export type Piece = {
  id: string;
  title: string;
  kind: "image" | "video";
  channel?: string | null;
  publish_on?: string | null;
  post_text?: string | null;
  formats?: string[];
  slots?: Record<string, string>;
  projects?: Record<string, string>;
};
type Body = {
  carousel?: CarouselCopy;
  brief?: Brief;
  plan?: { concept: string; key_messages: string[]; hooks: string[] } | null;
  storyboard?: Shot[];
  pieces?: Piece[];
};

export const CHANNEL: Record<string, string> = {
  instagram: "Instagram",
  youtube: "YouTube",
  whatsapp: "WhatsApp",
  linkedin: "LinkedIn",
  web: "Website",
  print: "Print",
};

export const channelWord = (c: string) => (CHANNEL[c] ? t(CHANNEL[c]) : c);

export function brandOptions(kits: Brand[]) {
  const names = new Map<string, number>();
  const labels = kits.map(({ kit }) => kit.name?.trim() || t("Brand kit"));
  for (const label of labels) names.set(label, (names.get(label) ?? 0) + 1);
  return kits.map(({ id }, index) => {
    const label = labels[index]!;
    const ambiguous = (names.get(label) ?? 0) > 1;
    return { value: id, label: ambiguous ? `${label} · ${id.slice(-6)}` : label };
  });
}

export function BriefForm({
  p,
  initial,
  onClose,
  returnTo,
}: {
  p?: ContentProject;
  initial?: {
    goal: string;
    offer: string;
    brand?: string;
    channel?: string;
    direction?: string;
    photo?: string;
  };
  onClose: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const [base] = useState(p);
  const was = ((base?.body ?? {}) as Body).brief ?? {};
  const brands = useOp("content.brands", {}, { topics: TOPICS });
  const [chosen, choose] = useState(base?.brand_id ?? initial?.brand);
  const can = useCan();
  const [seed] = useState(initial);
  const photo = seed?.photo;
  const showPhoto = !!photo && can("content.asset_get") && can("content.thumbnail") && can("content.assets");
  const picture = useOp("content.asset_get", { id: photo || "" }, { enabled: showPhoto, topics: TOPICS });
  const asset = showPhoto && !picture.error ? picture.data?.asset : undefined;
  const usable = asset?.id === photo && asset?.kind === "image" && asset.state === "active";
  const available = brands.data ?? [];
  const selected = chosen ?? (base || available.length === 1 ? available[0]?.id : undefined);
  const locked = ((base?.body as Body | undefined)?.pieces ?? []).some(
    (x) => Object.keys(x.projects ?? {}).length > 0,
  );
  const [title, setTitle] = useState(p?.title ?? "");
  const [b, setB] = useState<Brief>({
    goal: was.goal ?? initial?.goal ?? "",
    audience: was.audience ?? "",
    offer: was.offer ?? initial?.offer ?? "",
    channels: was.channels ?? [initial?.channel ?? "instagram"],
    tone: was.tone ?? initial?.direction ?? "",
    start: was.start ?? "",
    end: was.end ?? "",
    asset_ids: was.asset_ids ?? [],
    must_say: was.must_say ?? [],
  });
  const set = <K extends keyof Brief>(k: K, v: Brief[K]) => setB((x) => ({ ...x, [k]: v }));
  const save = useAction("content.project_save", {
    quiet: true,
    onSuccess: (made) => {
      onClose();
      if (!p) go(`/content/projects/${made.id}`);
    },
  });
  const clean: Brief = {
    ...b,
    offer: b.offer?.trim() || null,
    tone: b.tone?.trim() || null,
    start: b.start || null,
    end: b.end || null,
  };
  const withPhoto = !!photo && !!b.asset_ids?.includes(photo);
  const missingBrand = !!chosen && !!brands.data && !available.some((x) => x.id === chosen);
  const why =
    withPhoto && !usable
      ? t("Remove the unavailable photo first")
      : brands.isPending || brands.error
        ? t("Check the brand kits first")
        : missingBrand || (available.length > 0 && !available.some((x) => x.id === selected))
          ? t("Choose a brand kit first")
          : b.start && b.end && b.start > b.end
            ? t("Choose an end date after the start")
            : !title.trim()
              ? t("Give it a name first")
              : !b.goal?.trim()
                ? t("Say what it is for first")
                : !b.audience?.trim()
                  ? t("Say who it is for first")
                  : !b.channels?.length && t("Choose where it runs first");
  return (
    <Dialog
      returnTo={returnTo}
      open
      onOpenChange={(o) => !o && onClose()}
      title={p ? t("The brief") : t("New campaign")}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={why}
            onClick={() =>
              save.mutate({
                id: base?.id ?? null,
                version: base?.version ?? null,
                kind: p ? null : "campaign",
                title: title.trim(),
                body: { ...((base?.body ?? {}) as Body), brief: clean },
                brand_id: selected ?? null,
                note: p ? t("Changed the brief") : null,
              })
            }
          >
            {p ? t("Save the brief") : t("Start the campaign")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {(seed?.direction || photo) && (
          <div className="min-w-0 space-y-2 rounded-xl border border-line bg-inner p-3 text-sm">
            <p className="font-medium [overflow-wrap:anywhere]">{b.tone || t("From Studio")}</p>
            <p className="text-xs text-fg2">
              {t("Edit the visual direction under Tone. Export sizes follow the channels you choose.")}
            </p>
            {photo && (showPhoto || withPhoto) && (
              <div className="flex items-center gap-3 border-t border-line pt-2">
                {usable && <Thumb asset={asset} small />}
                <div className="min-w-0">
                  {(usable || withPhoto) && (
                    <Checkbox
                      label={t("Use this photo in the campaign")}
                      checked={withPhoto}
                      onChange={(on) =>
                        set(
                          "asset_ids",
                          on
                            ? [...(b.asset_ids ?? []), photo]
                            : (b.asset_ids ?? []).filter((id) => id !== photo),
                        )
                      }
                    />
                  )}
                  {usable ? (
                    <p className="text-xs text-fg2 [overflow-wrap:anywhere]">{asset.name}</p>
                  ) : (
                    <p className="text-xs text-fg2" role="status">
                      {picture.isPending && showPhoto
                        ? t("Loading the photo")
                        : t("The Studio photo is unavailable.")}
                    </p>
                  )}
                </div>
              </div>
            )}
          </div>
        )}
        <Field label={t("Name")}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        {available.length > 0 && (
          <Field
            label={t("Brand kit")}
            hint={
              locked
                ? t(
                    "Existing designs keep their original brand. Start a new campaign to use a different kit.",
                  )
                : undefined
            }
          >
            <Select disabled={locked} value={selected} onChange={choose} options={brandOptions(available)} />
          </Field>
        )}
        {missingBrand && !locked && (
          <Button size="sm" kind="ghost" onClick={() => choose(undefined)}>
            {t("Brand kit unavailable. Reset selection")}
          </Button>
        )}
        {brands.error && <ErrorNote error={brands.error} onRetry={() => void brands.refetch()} />}
        <Field label={t("What it is for")} hint={t("Such as: fill the open house on Sunday.")}>
          <SpokenText single value={b.goal ?? ""} write={(v) => set("goal", v)} />
        </Field>
        <Field label={t("Who it is for")}>
          <SpokenText single value={b.audience ?? ""} write={(v) => set("audience", v)} />
        </Field>
        <Field label={t("Offer")} optional>
          <SpokenText single value={b.offer ?? ""} write={(v) => set("offer", v)} />
        </Field>
        <fieldset className="flex flex-col gap-1">
          <legend className="mb-1 text-sm font-medium">{t("Where it runs")}</legend>
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            {Object.entries(CHANNEL).map(([id, label]) => (
              <Checkbox
                key={id}
                label={t(label)}
                checked={b.channels?.includes(id) ?? false}
                onChange={(v) =>
                  set(
                    "channels",
                    v ? [...(b.channels ?? []), id] : (b.channels ?? []).filter((c) => c !== id),
                  )
                }
              />
            ))}
          </div>
        </fieldset>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("Starts on")} optional>
            <Input type="date" value={b.start ?? ""} onChange={(e) => set("start", e.target.value)} />
          </Field>
          <Field label={t("Ends on")} optional>
            <Input type="date" value={b.end ?? ""} onChange={(e) => set("end", e.target.value)} />
          </Field>
        </div>
        <Field label={t("Tone")} optional>
          <SpokenText single value={b.tone ?? ""} write={(v) => set("tone", v)} />
        </Field>
        <Lines
          label={t("What must be said")}
          hint={t("Prices, legal lines. One per line.")}
          value={b.must_say ?? []}
          onChange={(v) => set("must_say", v)}
        />
        <Pick
          label={t("Pictures it may use")}
          chosen={b.asset_ids ?? []}
          onChange={(v) => set("asset_ids", v)}
        />
        <Pick
          kind="video"
          label={t("Videos it may use")}
          chosen={b.asset_ids ?? []}
          onChange={(v) => set("asset_ids", v)}
        />
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

export default function CampaignBody({ p }: { p: ContentProject }) {
  const can = useCan();
  const body = (p.body ?? {}) as Body;
  const brief = body.brief ?? {};
  const brands = useOp("content.brands", {}, { topics: TOPICS });
  const kit = p.brand_id ? brands.data?.find((b) => b.id === p.brand_id)?.kit : brands.data?.[0]?.kit;
  const [editing, setEditing] = useState(false);
  if (body.carousel)
    return (
      <>
        <CarouselSummary project={p} copy={body.carousel} pieces={body.pieces ?? []} />
        <CampaignPieces
          channel={channelWord}
          p={p}
          pieces={body.pieces ?? []}
          key={p.id}
          carousel={body.carousel}
        />
      </>
    );
  return (
    <>
      <Section
        title={t("The brief")}
        aside={
          can("content.project_save") && (
            <Button size="sm" onClick={() => setEditing(true)}>
              {t("Change")}
            </Button>
          )
        }
      >
        <dl className="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-[10rem_1fr]">
          {kit && (
            <>
              <dt className="text-mute">{t("Brand kit")}</dt>
              <dd className="flex items-center gap-2">
                <span>{kit.name}</span>
                <span className="flex gap-1" aria-hidden>
                  {kit.colours
                    ?.slice(0, 5)
                    .map((c, i) =>
                      c.hex && /^#(?:[a-f0-9]{6}|[a-f0-9]{8})$/i.test(c.hex) ? (
                        <span
                          key={i}
                          className="size-3 rounded-full border border-line"
                          style={{ backgroundColor: c.hex }}
                        />
                      ) : null,
                    )}
                </span>
              </dd>
            </>
          )}
          <dt className="text-mute">{t("What it is for")}</dt>
          <dd>{brief.goal}</dd>
          <dt className="text-mute">{t("Who it is for")}</dt>
          <dd>{brief.audience}</dd>
          {brief.offer && (
            <>
              <dt className="text-mute">{t("Offer")}</dt>
              <dd>{brief.offer}</dd>
            </>
          )}
          <dt className="text-mute">{t("Where it runs")}</dt>
          <dd>{(brief.channels ?? []).map(channelWord).join(", ")}</dd>
          {brief.tone && (
            <>
              <dt className="text-mute">{t("Tone")}</dt>
              <dd className="[overflow-wrap:anywhere]">{brief.tone}</dd>
            </>
          )}
          {(brief.start || brief.end) && (
            <>
              <dt className="text-mute">{t("When")}</dt>
              <dd className="nums">
                {brief.start && brief.end
                  ? t("{from} to {to}", { from: day(brief.start), to: day(brief.end) })
                  : day(brief.start ?? brief.end ?? "")}
              </dd>
            </>
          )}
          {!!brief.must_say?.length && (
            <>
              <dt className="text-mute">{t("What must be said")}</dt>
              <dd>{brief.must_say.join("; ")}</dd>
            </>
          )}
        </dl>
        {!!brief.asset_ids?.length && (
          <ul className="mt-3 flex flex-wrap gap-2" aria-label={t("Campaign pictures and videos")}>
            {brief.asset_ids.map((id) => (
              <li key={id}>
                <ThumbOf id={id} small />
              </li>
            ))}
          </ul>
        )}
      </Section>
      {editing && <BriefForm key={"brief-" + p.id} p={p} onClose={() => setEditing(false)} />}
      <Plan p={p} body={body} />
      {!!body.storyboard?.length && <Storyboard key={"shots-" + p.id} p={p} shots={body.storyboard} />}
      <CampaignPieces channel={channelWord} p={p} pieces={body.pieces ?? []} key={p.id} />
    </>
  );
}

function Plan({ p, body }: { p: ContentProject; body: Body }) {
  const can = useCan();
  const [notes, setNotes] = useState<string[]>([]);
  const plan = useAction("content.campaign_plan", { quiet: true, onSuccess: (r) => setNotes(r.notes) });
  return (
    <Section
      title={t("Plan")}
      aside={
        can("content.campaign_plan") && (
          <Button
            size="sm"
            kind={body.plan ? "plain" : "primary"}
            busy={plan.isPending}
            onClick={() => plan.mutate({ id: p.id })}
          >
            {body.plan ? t("Draft it again") : t("Draft a plan")}
          </Button>
        )
      }
    >
      {body.plan ? (
        <div className="flex flex-col gap-3 text-sm">
          <p>{body.plan.concept}</p>
          {!!body.plan.key_messages.length && (
            <div>
              <h3 className="font-medium">{t("Key messages")}</h3>
              <ul className="list-disc pl-5">
                {body.plan.key_messages.map((m) => (
                  <li key={m}>{m}</li>
                ))}
              </ul>
            </div>
          )}
          {!!body.plan.hooks.length && (
            <div>
              <h3 className="font-medium">{t("Hooks")}</h3>
              <ul className="list-disc pl-5">
                {body.plan.hooks.map((m) => (
                  <li key={m}>{m}</li>
                ))}
              </ul>
            </div>
          )}
        </div>
      ) : (
        <p className="text-sm text-fg2">
          {t(
            "An agent uses your brief, brand kit, pictures and videos to draft a concept, storyboard and campaign assets. Drafting again replaces them.",
          )}
        </p>
      )}
      {notes.length > 0 && (
        <ul className="mt-3 text-sm text-mute">
          {notes.map((n) => (
            <li key={n}>{said(n)}</li>
          ))}
        </ul>
      )}
      {plan.error && <ErrorNote error={plan.error} />}
    </Section>
  );
}
