import { SpokenText } from "@/features/chat/spoken-text";
import { PhotoEditor } from "./photo";
import type { CreationAccess } from "./navigation";
import { WordCut } from "./word-cut";
import { Carousel } from "./carousel";
import { ExportSet } from "./export-set";
import { Camera, GalleryHorizontalEnd, Clapperboard, Megaphone, MessagesSquare } from "lucide-react";
import { FormatStudy } from "./format-study";
import { StudioTools, type Start } from "./studio-tools";
import { useEffect, useRef, useState } from "react";
import { asError, useOp, useWorkspace } from "@/engine";
import { readDraft, useDraftId, writeDraft } from "./draft";
import { said } from "@/i18n/said";
import { t } from "@/i18n";
import { Button, confirm, ErrorNote, Field, Segmented, Select } from "@/kit";
import { useCan } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";
import { BriefForm, channelWord, brandOptions } from "./campaign";
import { TOPICS, Pick } from "./common";
import { Form as Generate } from "./generate";
import { Canvas } from "./canvas";
import { Starts, formats, Recent } from "./starts";
import { useStartChat } from "@/features/chat/send";
import { DesignForm } from "./templates";
import { VideoForm } from "./video";
import { WalkthroughForm } from "./walkthrough";

type Idea = {
  brand: string;
  photo: string;
  template: string;
  message: string;
  extra: string;
  preset: string;
  theme: string;
};
const empty: Idea = {
  template: "horizon",
  brand: "",
  photo: "",
  message: "",
  extra: "",
  preset: "instagram_portrait",
  theme: "angles",
};

export function Studio({ access }: { access: CreationAccess }) {
  const key = useDraftId("post");
  return key ? <WorkspaceStudio key={key} draftKey={key} access={access} /> : null;
}
function WorkspaceStudio({ draftKey, access }: { draftKey: string; access: CreationAccess }) {
  const [idea, put] = useState<Idea>(() => {
    const value = readDraft<Idea>(draftKey);
    return value && Object.values(value).every((v) => typeof v === "string") ? { ...empty, ...value } : empty;
  });
  const { message, extra, preset } = idea;
  useEffect(() => {
    writeDraft(
      draftKey,
      Object.keys(empty).some((k) => idea[k as keyof Idea] !== empty[k as keyof Idea]) ? idea : null,
    );
  }, [draftKey, idea]);
  const prompt = [message.trim(), extra.trim()].filter(Boolean).join("\n");

  const can = useCan();
  const [start, set] = useState<Start | null>(null);
  const { generate, carousel, project, design, video } = access;
  const [tool, choose] = useQueryValue("tool");
  const photo = access.photo && (tool === "photo" || tool === "background");
  const cut = access.cut && tool === "cut";
  const close = () => {
    set(null);
    if (photo || cut) choose(null);
  };
  const post = usePostContext(idea, design);
  return (
    <section aria-label={t("Create content")} className="@container mb-7 flex min-w-0 flex-col gap-4">
      {can("content.projects") && can("content.project_get") && <Recent />}
      <div className="flex flex-wrap items-center gap-2">
        {design && (
          <h2 className="mr-auto text-lg font-semibold @max-[30rem]:w-full">{t("Create a post")}</h2>
        )}
        {video && (
          <Button size="sm" icon={Clapperboard} onClick={() => set("video")}>
            {t("Reel or video")}
          </Button>
        )}
        {carousel && (
          <Button size="sm" icon={GalleryHorizontalEnd} onClick={() => set("carousel")}>
            {t("Carousel")}
          </Button>
        )}
        <StudioTools access={access} start={set} />
      </div>
      {design && <Post idea={idea} context={post} edit={(patch) => put((old) => ({ ...old, ...patch }))} />}
      <div className="flex flex-wrap items-center gap-1 empty:hidden">
        {project && (
          <Button
            kind="ghost"
            icon={Megaphone}
            why={design && post.loading && t("Loading the design")}
            onClick={() => set("campaign")}
          >
            {t("Plan a campaign")}
          </Button>
        )}
        <FormatStudy />
      </div>
      {start === "carousel" && carousel && <Carousel seed={idea} close={close} />}
      {start === "campaign" && project && (
        <BriefForm initial={design ? post.seed : undefined} onClose={close} />
      )}
      {(photo || (access.photo && start === "photo")) && (
        <PhotoEditor close={close} cutout={tool === "background"} />
      )}
      {(cut || (access.cut && start === "cut")) && <WordCut onClose={close} />}
      {start === "video" && video && <VideoForm onClose={close} />}
      {start === "tour" && project && <WalkthroughForm onClose={close} />}
      {generate && start && typeof start === "object" && (
        <Generate
          initialKind={start.kind}
          initialPrompt={prompt}
          initialAspect={
            preset === "instagram_portrait"
              ? "4:5"
              : preset === "instagram_story"
                ? "9:16"
                : preset === "linkedin_landscape"
                  ? "16:9"
                  : "1:1"
          }
          initialProvider={start.provider}
          onClose={close}
          onMade={() => go("/content?view=generations")}
        />
      )}
    </section>
  );
}

// Both destinations use the visible design. Keep hidden fields in the draft only.
function usePostContext(idea: Idea, enabled: boolean) {
  const can = useCan();
  const templates = useOp("content.templates", {}, { topics: TOPICS, enabled });
  const presets = useOp("content.presets", {}, { enabled });
  const brands = useOp("content.brands", {}, { topics: TOPICS, enabled });
  const template = templates.data?.some((tpl) => tpl.id === idea.template) ? idea.template : "announcement";
  const options = [
    { value: "horizon", label: t("Horizon") },
    { value: "orbit", label: t("Orbit") },
    { value: "bloom", label: t("Bloom") },
    { value: "announcement", label: t("Classic") },
    { value: "quote_card", label: t("Quote") },
    { value: "photo_headline", label: t("Photo") },
  ].filter((v) => templates.data?.some((tpl) => tpl.id === v.value));
  const selected = templates.data?.find((x) => x.id === template);
  const photo = selected?.required.includes("photo");
  const size = presets.data?.find((x) => x.id === idea.preset);
  const layout = options.find((o) => o.value === template)?.label ?? said(selected?.title ?? "");
  const format = formats().find((f) => f.value === idea.preset)?.label;
  const direction =
    size && format && layout
      ? [layout, channelWord(size.platform), format, `${size.width} × ${size.height} px`].join(" · ")
      : undefined;
  const kits = brandOptions(brands.data ?? []);
  const current = idea.brand ? kits.find((k) => k.value === idea.brand) : kits[0];
  const brand = current?.value;
  const extra = template === "thumbnail_bold" ? "" : idea.extra.trim();
  const quote = template === "quote_card";
  const goal =
    quote && extra ? [idea.message.trim(), extra].filter(Boolean).join(" — ") : idea.message.trim();
  const offer = quote ? "" : extra;
  const picture =
    photo && can("content.asset_get") && can("content.assets") && can("content.thumbnail") ? idea.photo : "";
  const pictureCheck = useOp(
    "content.asset_get",
    { id: picture },
    { enabled: enabled && !!picture, topics: TOPICS },
  );
  const readyPhoto =
    !!picture &&
    !pictureCheck.error &&
    pictureCheck.data?.asset.id === picture &&
    pictureCheck.data.asset.state === "active" &&
    pictureCheck.data.asset.kind === "image";
  const started = Boolean(
    goal || extra || idea.brand || picture || template !== empty.template || idea.preset !== empty.preset,
  );
  const seed = started
    ? { goal, offer, brand: idea.brand || brand, direction, channel: size?.platform, photo: picture }
    : undefined;
  return {
    templates,
    options,
    selected,
    template,
    layout,
    photo,
    size,
    kits,
    brand,
    quote,
    seed,
    loading: templates.isPending || presets.isPending || brands.isPending,
    issue: brands.error ? brands : presets.error ? presets : null,
    readyPhoto,
    unavailable: !!idea.brand && !current && !!brands.data,
    description: [current?.label, direction].filter(Boolean).join(" · "),
  };
}

function Post({
  idea,
  context,
  edit,
}: {
  idea: Idea;
  context: ReturnType<typeof usePostContext>;
  edit: (patch: Partial<Idea>) => void;
}) {
  const { message, preset, theme } = idea;
  const {
    templates,
    options,
    selected,
    template,
    layout,
    photo,
    size,
    kits,
    brand,
    quote,
    seed,
    loading,
    issue,
    unavailable,
    readyPhoto,
    description,
  } = context;
  const extra = template === "thumbnail_bold" ? "" : idea.extra;
  const can = useCan();
  const workspace = useWorkspace();
  const trigger = useRef<HTMLButtonElement>(null);

  const [open, set] = useState(false);
  const title = quote ? t("Quote") : t("Headline");
  const [seeMore, more] = useState(false);
  const other = templates.data?.filter((tpl) => !options.some((o) => o.value === tpl.id)) ?? [];
  const roles = [
    {
      value: "angles",
      label: t("Three campaign ideas"),
      prompt: t("Draft three campaign ideas. Give each one a headline, a caption and a call to action."),
    },
    {
      value: "script",
      label: t("Short video script"),
      prompt: t(
        "Write a 30-second video script with a hook, shot timings, voiceover and on-screen text. Flag any footage we still need.",
      ),
    },
    {
      value: "week",
      label: t("A week of posts"),
      prompt: t(
        "Plan seven posts for the next week with dates, channels, captions, visual briefs and one measurable goal each.",
      ),
    },
    {
      value: "review",
      label: t("Review the offer"),
      prompt: t(
        "Review my offer for clarity and missing evidence. Suggest two rewrites without inventing results, testimonials or prices.",
      ),
    },
  ];
  const task = roles.find((r) => r.value === theme) ?? roles[0]!;

  const slots: Record<string, string> = {
    [quote ? "quote" : "headline"]: message.trim(),
    [quote ? "name" : template === "listing_card" ? "features" : "subline"]: extra.trim(),
  };
  if (photo && idea.photo) slots.photo = idea.photo;
  const request = [
    task.prompt,
    description,
    seed?.goal && [quote ? t("Quote") : t("Goal"), seed.goal].join(" — "),
    seed?.offer && [t("Offer"), seed.offer].join(" — "),
    readyPhoto && t("I have a photo for this layout. Leave space for it. No image is attached."),
    t("Ask one question if the audience or offer is unclear. Do not spend, send or publish."),
  ]
    .filter(Boolean)
    .join("\n");
  const startChat = useStartChat();
  const [sending, send] = useState(false);
  const [failure, failed] = useState<unknown>();
  const brief = async () => {
    send(true);
    failed(undefined);
    try {
      await startChat({ text: request, files: [], to: [] });
    } catch (e) {
      failed(e);
    } finally {
      send(false);
    }
  };
  if (templates.error) return <ErrorNote error={templates.error} onRetry={() => void templates.refetch()} />;
  if (!options.length) return null;
  const previewName = message.trim() || workspace.name;
  return (
    <div className="grid min-w-0 items-start gap-4 @[42rem]:grid-cols-[4.5rem_minmax(0,1fr)_minmax(18rem,34%)] @[52rem]:gap-6">
      <Starts
        selected={template}
        options={options}
        choose={(template) => {
          edit({ template });
          more(false);
        }}
        name={previewName}
        line={extra.trim()}
        brand={brand}
      />
      <div className="flex min-w-0 flex-col gap-2 @[42rem]:self-stretch">
        <div className="flex min-w-0 flex-1 flex-col items-center justify-center gap-3 overflow-hidden rounded-xl bg-inner p-4 [--poster-height:15rem] @md:[--poster-height:21rem] @[42rem]:[--poster-height:27rem]">
          {photo && !idea.photo ? (
            <button
              type="button"
              className="flex flex-col items-center gap-3 rounded-lg px-4 py-10 text-sm hover:bg-hover"
              onClick={() => set(true)}
            >
              <Camera size={32} />
              {t("Choose or add a photo in the next step.")}
            </button>
          ) : (
            <Canvas
              presentation="poster"
              brand={brand}
              body={{ template, preset, slots: { ...slots, [quote ? "quote" : "headline"]: previewName } }}
            />
          )}
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-fg2">
          {size && <span>{channelWord(size.platform)}</span>}
          {size && (
            <span className="nums">
              {size.width} × {size.height} px
            </span>
          )}
        </div>
      </div>
      <div className="min-w-0 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          {!seeMore && selected && other.includes(selected) ? (
            <Button kind="ghost" size="sm" onClick={() => more(true)}>
              {said(selected.title)}
            </Button>
          ) : (
            <span className="min-w-0 truncate font-medium">{layout}</span>
          )}
          {other.length > 0 && (
            <Button kind="ghost" size="sm" onClick={() => more(!seeMore)} aria-expanded={seeMore}>
              {t("All layouts")}
            </Button>
          )}
          {(message || extra || idea.photo || idea.brand) && (
            <Button
              size="sm"
              kind="ghost"
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Clear this idea?"),
                    about: t("Your saved projects will stay."),
                    action: t("Clear"),
                  })
                )
                  edit(empty);
              }}
            >
              {t("Clear")}
            </Button>
          )}
        </div>
        {seeMore && (
          <Field label={t("Layout")} hint={selected ? said(selected.description) : undefined}>
            <Select
              value={template}
              options={(templates.data ?? []).map((tpl) => ({ value: tpl.id, label: said(tpl.title) }))}
              onChange={(template) => edit({ template })}
            />
          </Field>
        )}
        {photo && (
          <Pick
            label={t("Photo")}
            one
            chosen={idea.photo ? [idea.photo] : []}
            onChange={(ids) => edit({ photo: ids[0] ?? "" })}
          />
        )}
        <Field label={title}>
          <SpokenText
            single
            aria-label={title}
            placeholder={quote ? t("Paste a quote or testimonial") : t("What do you want to announce?")}
            value={message}
            write={(message) => edit({ message })}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                set(true);
              }
            }}
          />
        </Field>
        {template !== "thumbnail_bold" && (
          <Field label={quote ? t("Who said it") : t("Line under it")}>
            <SpokenText
              single
              aria-label={quote ? t("Who said it") : t("Line under it")}
              placeholder={quote ? t("Who said it") : t("Add a supporting line")}
              value={extra}
              write={(extra) => edit({ extra })}
            />
          </Field>
        )}
        {kits.length > 0 && (
          <Field label={t("Brand kit")}>
            <Select value={brand ?? ""} options={kits} onChange={(brand) => edit({ brand })} />
          </Field>
        )}
        {issue?.error && <ErrorNote error={issue.error} onRetry={() => void issue.refetch()} />}
        {unavailable && (
          <Button kind="ghost" size="sm" onClick={() => edit({ brand: "" })}>
            {t("Brand kit unavailable. Reset selection")}
          </Button>
        )}
        <Field label={t("Size")}>
          <Segmented
            label={t("Size")}
            value={preset}
            onChange={(preset) => edit({ preset })}
            className="h-auto! min-h-8 flex-wrap [&_button]:flex-1 [&_button]:justify-center [&_button]:px-1.5"
            options={formats()}
          />
        </Field>
        <div className="flex flex-wrap items-center gap-1.5">
          <Button ref={trigger} kind="primary" onClick={() => set(true)}>
            {t("Continue to design")}
          </Button>
          {selected && (
            <ExportSet
              template={template}
              slots={Object.fromEntries(Object.entries(slots).filter(([k]) => selected.slots.includes(k)))}
              brand={brand}
              preset={preset}
              why={
                !message.trim()
                  ? t("Write your idea first")
                  : photo && !idea.photo
                    ? t("Choose a photo first")
                    : false
              }
            />
          )}
        </div>
        {can("messages.send") && can("conversations.create") && (
          <div className="space-y-2 border-t border-line pt-3">
            <p className="text-sm font-medium">{t("Ask your agent")}</p>
            <div className="flex flex-col items-start gap-2">
              <div className="min-w-0 w-full">
                <Select
                  label={t("Creative task")}
                  value={theme}
                  onChange={(theme) => edit({ theme })}
                  options={roles}
                />
              </div>
              <details className="peer w-full min-w-0 text-sm text-fg2">
                <summary className="cursor-pointer font-medium text-fg">{t("Review message")}</summary>
                <p className="mt-2 whitespace-pre-wrap rounded-lg border border-line bg-inner p-3 [overflow-wrap:anywhere]">
                  {request}
                </p>
              </details>
              <p className="text-xs text-fg2 peer-open:hidden [overflow-wrap:anywhere]">
                {description}
                {photo && <span className="whitespace-nowrap"> · {t("Text only")}</span>}
              </p>
              <Button
                icon={MessagesSquare}
                busy={sending}
                why={
                  !message.trim()
                    ? t("Write your idea first")
                    : loading
                      ? t("Loading the design")
                      : issue || unavailable || !size
                        ? t("Check the design first")
                        : false
                }
                onClick={() => void brief()}
              >
                {theme === "angles" ? t("Brainstorm in chat") : t("Start in chat")}
              </Button>
            </div>
          </div>
        )}
        {Boolean(failure) && <ErrorNote error={asError(failure)} />}
      </div>
      {open && (
        <DesignForm
          returnTo={trigger}
          initial={{
            template: selected?.id ?? options[0]!.value,
            brand,
            slots,
            preset,
          }}
          onClose={() => set(false)}
        />
      )}
    </div>
  );
}
