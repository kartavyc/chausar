import { SpokenText } from "@/features/chat/spoken-text";
import { useState } from "react";
import type { AccountView, Asset, ChannelView, PostPreview } from "@/contracts";
import { useOp, useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Select, Waiting } from "@/kit";
import { Link } from "@/shell/router";
import { useCan } from "@/shell/role";
import { PostDialog } from "../social/post";
import { local } from "../social/words";
import { Player } from "./assets";
import { TOPICS } from "./common";

export function usePostDraft() {
  const has = useHas("content.post_preview");
  const can = useCan();
  return (
    has &&
    can("content.post_preview") &&
    can("content.piece_to_post") &&
    can("social.schedule") &&
    can("social.channels") &&
    can("social.get") &&
    can("content.asset_get") &&
    can("content.asset_link")
  );
}

export type Handoff = {
  campaign: string;
  version: number;
  piece: string;
  format: string;
  render: string;
  asset: string;
  label: string;
};

export function PostDraft({ source, close }: { source: Handoff; close: () => void }) {
  const [saved, show] = useState("");
  const image = useOp("content.asset_get", { id: source.asset }, { topics: TOPICS, enabled: !saved });
  const preview = useOp(
    "content.post_preview",
    { campaign_id: source.campaign, piece_id: source.piece, format: source.format },
    { topics: TOPICS, enabled: !saved },
  );
  const choices = useOp("social.channels", {}, { topics: ["connections"], enabled: !saved });
  const original = image.data?.asset;
  const next = preview.data;
  const error = preview.error || choices.error || image.error;
  if (saved) return <PostDialog id={saved} onClose={close} notice={t("Post draft saved")} />;
  const stale =
    next &&
    (next.campaign_version !== source.version ||
      next.render_id !== source.render ||
      next.asset_id !== source.asset ||
      next.format !== source.format ||
      (original && (original.sha256 !== next.sha256 || original.kind !== "image")));
  if (error || stale || !original || !next || !choices.data)
    return (
      <Dialog open title={t("Create post draft")} onOpenChange={(o) => !o && close()}>
        {error ? (
          <ErrorNote error={error} />
        ) : stale ? (
          <p role="alert">{t("This campaign changed. Reopen it to review the latest approved image.")}</p>
        ) : (
          <Waiting />
        )}
      </Dialog>
    );
  return (
    <Compose
      source={source}
      image={original}
      latest={next}
      channels={choices.data.channels}
      close={close}
      onSaved={show}
    />
  );
}

function planned(day?: string | null) {
  if (day && /^\d{4}-\d{2}-\d{2}$/.test(day)) return day + "T10:00";
  return local(Date.now() + 86400000);
}

function Compose({
  source,
  image,
  latest,
  channels,
  close,
  onSaved,
}: {
  source: Handoff;
  image: Asset;
  latest: PostPreview;
  channels: ChannelView[];
  close: () => void;
  onSaved: (id: string) => void;
}) {
  // Freeze the reviewed text and brand, even when another window refreshes.
  const [proof] = useState(latest);
  const can = useCan();
  const [loaded, ready] = useState(false);
  const [text, write] = useState(proof.text);
  const [alt, describe] = useState(proof.alt_text ?? "");
  const [at, time] = useState(() => planned(proof.publish_on));
  const [ad, advert] = useState(false);
  const [channel, choose] = useState(() => channels.find((c) => c.id === proof.channel)?.id ?? "");
  const [account, connect] = useState<AccountView>();
  const destination = channels.find((c) => c.id === channel);
  // Only a Facebook Page accepts the exact file itself. A public Instagram
  // URL could point to a different image from the one just reviewed.
  const accounts =
    destination?.id === "facebook_page" && destination.connectable
      ? destination.accounts.filter((a) => a.works)
      : [];
  const changed =
    !!account &&
    !accounts.some(
      (a) =>
        a.id === account.id &&
        a.client_id === account.client_id &&
        a.name === account.name &&
        a.client === account.client,
    );
  const missing = proof.lines.filter((line) => line.trim() && !text.includes(line));
  const ms = new Date(at).getTime();
  const save = useAction("social.schedule", {
    quiet: true,
    onSuccess: (p) => {
      onSaved(p.id);
    },
  });
  const blocked =
    proof.seen !== latest.seen
      ? t("This campaign changed. Reopen it to review the latest approved image.")
      : changed
        ? t("This account changed. Choose the destination again.")
        : !destination
          ? t("Choose where to post")
          : !Number.isFinite(ms)
            ? t("Give a time")
            : local(ms) !== at
              ? t("This time does not exist in your time zone. Choose a different time.")
              : proof.text.trim() && !text.trim()
                ? t("Write a caption or keep the campaign wording.")
                : proof.alt_text && !alt.trim()
                  ? t("Keep the image description or replace it.")
                  : !loaded
                    ? t("Save after checking the image.")
                    : undefined;
  function submit() {
    if (blocked || save.isPending || !destination) return;
    save.mutate({
      campaign_id: source.campaign,
      piece_id: source.piece,
      format: source.format,
      expected_piece: proof.seen,
      channel: destination.id,
      connection_id: account?.id,
      about_id: account?.client_id,
      text: text.trim(),
      alt_text: alt.trim() || undefined,
      ad,
      due_at: ms,
    });
  }
  return (
    <Dialog
      open
      width="lg"
      title={t("Create post draft")}
      about={t(
        "The approved image is copied to Files. Your edits apply only to this post. Nothing is published.",
      )}
      onOpenChange={(o) => !o && !save.isPending && close()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={save.isPending} why={blocked} onClick={submit}>
            {t("Save post draft")}
          </Button>
        </>
      }
    >
      <div className="grid gap-4 sm:grid-cols-[minmax(0,0.84fr)_minmax(0,1.16fr)]">
        <div className="min-w-0 space-y-2 wrap-anywhere">
          <div className="rounded-xl bg-inner p-2 [&_img]:max-h-56! narrow:[&_img]:max-h-44!">
            <Player asset={image} onReady={() => ready(true)} />
          </div>
          <p className="font-medium">{proof.title}</p>
          {proof.brand_name && <p className="text-sm text-fg2">{proof.brand_name}</p>}
          <p className="text-sm text-mute">
            {t("Approved image · Version {n}", { n: proof.project_version })}
            <br />
            {source.label}
          </p>
          {proof.ai_made && <p className="text-sm">{t("This image uses AI. Say so in the caption.")}</p>}
          {proof.lines.length > 0 && (
            <div className="space-y-2 rounded-md border border-line p-3">
              <h3 className="text-sm font-medium">{t("Required wording")}</h3>
              {proof.lines.map((l, i) => (
                <p key={i} className="whitespace-pre-wrap text-sm">
                  {l}
                </p>
              ))}
              {missing.length > 0 && (
                <Button
                  size="sm"
                  disabled={save.isPending}
                  onClick={() => write([text.trim(), ...missing].filter(Boolean).join("\n\n"))}
                >
                  {t("Include required lines")}
                </Button>
              )}
            </div>
          )}
        </div>
        <fieldset disabled={save.isPending} className="min-w-0 space-y-2">
          <Field label={t("Where")}>
            <Select
              value={channel}
              onChange={(id) => {
                choose(id);
                connect(undefined);
              }}
              options={[
                { value: "", label: t("Choose where to post") },
                ...channels.map((c) => ({ value: c.id, label: c.name })),
              ]}
            />
          </Field>
          {accounts.length || account ? (
            <Field label={t("Account")}>
              <Select
                value={account?.id ?? ""}
                onChange={(id) => connect(accounts.find((a) => a.id === id))}
                options={[
                  { value: "", label: t("Posting by hand") },
                  ...accounts.map((a) => ({
                    value: a.id,
                    label: a.client ? a.name + " · " + a.client : a.name,
                  })),
                ]}
              />
            </Field>
          ) : null}
          {destination && (
            <p className="text-sm text-fg2">
              {account
                ? account.client
                  ? t("This draft is for {client}. Approve it in Posts before it can go out.", {
                      client: account.client,
                    })
                  : t("Review and approve this draft in Posts before it can go out.")
                : channel === "instagram"
                  ? t("Instagram needs a public image link. This draft is for posting by hand.")
                  : t("Post by hand using the image and caption in Posts.")}
            </p>
          )}
          <Field label={t("Post text")}>
            <SpokenText value={text} write={write} />
          </Field>
          <Field label={t("Picture description")} hint={t("For people who cannot see the picture.")}>
            <SpokenText single value={alt} write={describe} />
          </Field>
          <Field label={t("When to post (local time)")}>
            <Input type="datetime-local" value={at} onChange={(e) => time(e.target.value)} />
          </Field>
          <Checkbox checked={ad} disabled={save.isPending} onChange={advert} label={t("It is an advert")} />
          {blocked && (
            <p role="status" className="text-sm text-fg2">
              {blocked}
            </p>
          )}
          {save.error && (
            <>
              <ErrorNote error={save.error} />
              {can("social.month") && (
                <Link className="text-link underline" to={"/content?view=posts&month=" + at.slice(0, 7)}>
                  {t("Open Posts")}
                </Link>
              )}
            </>
          )}
        </fieldset>
      </div>
    </Dialog>
  );
}
