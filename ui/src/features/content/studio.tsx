import { SpokenText } from "@/features/chat/spoken-text";
import { WordCut } from "./word-cut";
import { Carousel } from "./carousel";
import { ExportSet } from "./export-set";
import {
  GalleryHorizontalEnd,
  Link2,
  Scissors,
  Camera,
  Clapperboard,
  Megaphone,
  Mic,
  Sparkles,
  MessagesSquare,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { GenKind } from "@/contracts";
import { asError, useHas, useOp, useWorkspace } from "@/engine";
import { destinations } from "@/features/connections/catalog";
import { Add } from "@/features/connections/servers";
import { readDraft, useDraftId, writeDraft } from "./draft";
import { said } from "@/i18n/said";
import { t } from "@/i18n";
import { Button, confirm, ErrorNote, Field, Segmented, Select } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { BriefForm } from "./campaign";
import { TOPICS, Pick } from "./common";
import { Form as Generate } from "./generate";
import { Canvas } from "./canvas";
import { Starts, formats, Recent } from "./starts";
import { useStartChat } from "@/features/chat/send";
import { DesignForm } from "./templates";
import { VideoForm } from "./video";
import { WalkthroughForm } from "./walkthrough";

type Start = "carousel" | "campaign" | "tour" | "cut" | "video" | { kind: GenKind; provider?: string };

/** Keep the library useful before there are any files, without populating it with examples. */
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

export function Studio() {
  const key = useDraftId("post");
  return key ? <WorkspaceStudio key={key} draftKey={key} /> : null;
}
function WorkspaceStudio({ draftKey }: { draftKey: string }) {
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
  const close = () => set(null);
  const generate = can("content.generate");
  const carousel = useHas("content.carousel_create") && can("content.carousel_create");
  const project = can("content.project_save");
  const design = can("content.design_from_template");
  const video = can("content.video_create");

  if (!(generate || project || design || video)) return null;
  return (
    <section aria-label={t("Create content")} className="mb-6 flex min-w-0 flex-col gap-4">
      <div className="order-2 flex flex-wrap gap-1 lg:order-none">
        {carousel && (
          <Button kind="ghost" icon={GalleryHorizontalEnd} onClick={() => set("carousel")}>
            {t("Carousel")}
          </Button>
        )}
        {project && (
          <Button kind="ghost" icon={Megaphone} onClick={() => set("campaign")}>
            {t("Plan a campaign")}
          </Button>
        )}
        <Button kind="ghost" icon={Link2} onClick={() => go("/content/links")}>
          {t("SEO link review")}
        </Button>
        {video && (
          <Button kind="ghost" icon={Clapperboard} onClick={() => set("video")}>
            {t("Video editor")}
          </Button>
        )}
        {project && video && (
          <Button kind="ghost" icon={Scissors} onClick={() => set("cut")}>
            {t("Cut from words")}
          </Button>
        )}
        {project && (
          <Button kind="ghost" icon={Camera} onClick={() => set("tour")}>
            {t("Walkthrough")}
          </Button>
        )}
        {generate && (
          <Button kind="ghost" icon={Mic} onClick={() => set({ kind: "voice" })}>
            {t("Voiceover")}
          </Button>
        )}
        {generate && (
          <Button kind="ghost" icon={Sparkles} onClick={() => set({ kind: "image" })}>
            {t("Make with AI")}
          </Button>
        )}
        {generate && <Connections onMake={() => set({ kind: "video", provider: "higgsfield" })} />}
      </div>
      {design && <Post idea={idea} edit={(patch) => put((old) => ({ ...old, ...patch }))} />}
      <div className="order-3 space-y-4">
        <Recent />
      </div>
      {start === "carousel" && <Carousel seed={idea} close={close} />}
      {start === "campaign" && (
        <BriefForm initial={{ goal: message.trim(), offer: extra.trim() }} onClose={close} />
      )}
      {start === "cut" && <WordCut onClose={close} />}
      {start === "video" && <VideoForm onClose={close} />}
      {start === "tour" && <WalkthroughForm onClose={close} />}
      {start && typeof start === "object" && (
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

function Post({ idea, edit }: { idea: Idea; edit: (patch: Partial<Idea>) => void }) {
  const { message, preset, extra, theme } = idea;
  const templates = useOp("content.templates", {}, { topics: TOPICS });
  const template = templates.data?.some((tpl) => tpl.id === idea.template) ? idea.template : "announcement";
  const workspace = useWorkspace();
  const trigger = useRef<HTMLButtonElement>(null);

  const [open, set] = useState(false);
  const quote = template === "quote_card";

  const title = quote ? t("Quote") : t("Headline");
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
  const presets = useOp("content.presets", {});
  const size = presets.data?.find((x) => x.id === preset);
  const brands = useOp("content.brands", {}, { topics: TOPICS });
  const can = useCan();
  const brand = brands.data?.find((b) => b.id === idea.brand)?.id ?? brands.data?.[0]?.id;
  const startChat = useStartChat();
  const [sending, send] = useState(false);
  const [failure, failed] = useState<unknown>();
  const brief = async () => {
    send(true);
    failed(undefined);
    try {
      await startChat({
        text: t(
          "{task} Check our brand and library before recommending visuals. Ask one question if the audience or offer is unclear. Do not spend, send or publish. {idea}",
          { task: task.prompt, idea: [message.trim(), extra.trim()].filter(Boolean).join("\n") },
        ),
        files: [],
        to: [],
      });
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
    <div className="grid min-w-0 items-start gap-4 lg:grid-cols-[5rem_minmax(0,1fr)_22rem] lg:gap-5">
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
      <div className="flex min-w-0 flex-col gap-2 lg:self-stretch">
        <div className="flex min-w-0 flex-1 flex-col items-center justify-center gap-3 overflow-hidden rounded-xl border border-line bg-inner p-4 [--poster-height:15rem] sm:[--poster-height:23rem] lg:[--poster-height:27rem]">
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
          <span>{options.find((o) => o.value === template)?.label ?? said(selected?.title ?? "")}</span>
          {size && (
            <span className="nums">
              {size.width} × {size.height} px
            </span>
          )}
        </div>
      </div>
      <div className="min-w-0 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="mr-auto text-lg font-semibold">{t("Create a post")}</h2>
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
        {!seeMore && selected && other.includes(selected) && (
          <Button kind="ghost" size="sm" onClick={() => more(true)}>
            {said(selected.title)}
          </Button>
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
        {Boolean(brands.data?.length) && (
          <Field label={t("Brand kit")}>
            <Select
              value={brand ?? ""}
              options={(brands.data ?? []).map((b) => ({ value: b.id, label: b.kit.name || b.id }))}
              onChange={(brand) => edit({ brand })}
            />
          </Field>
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
              <p className="text-sm text-fg2">{task.prompt}</p>
              <Button
                icon={MessagesSquare}
                busy={sending}
                why={!message.trim() && t("Write your idea first")}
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

/** Offer actual provider setup, without sending a prompt, uploading files or starting a paid job. */
function Connections({ onMake }: { onMake: () => void }) {
  const owner = useOwner();
  const providers = useOp("content.providers", {}, { topics: [...TOPICS, "connections"] });
  const h = providers.data?.find((p) => p.id === "higgsfield" && p.kinds.includes("video"));
  const mcp = useHas("mcp.list");
  if (!owner) return null;
  return (
    <div className="ml-auto flex flex-wrap items-center gap-1 text-sm text-fg2">
      {providers.error && <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />}
      {h?.connector && (
        <span className="flex flex-wrap items-center gap-2">
          <Button
            aria-description={t("Photo to video")}
            size="sm"
            onClick={() => (h.connected ? onMake() : openPanel("connector", h.connector!))}
          >
            {h.connected ? t("Use Higgsfield") : t("Connect Higgsfield")}
          </Button>
        </span>
      )}
      {mcp && <Ads />}
    </div>
  );
}

function Ads() {
  const [open, set] = useState(false);
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const add = useHas("mcp.add");
  const atria = destinations.find((d) => d.name === "Atria");
  if (servers.error) return <ErrorNote error={servers.error} onRetry={() => void servers.refetch()} />;
  if (!atria || !servers.data) return null;
  const server = servers.data.find(
    (s) =>
      s.state !== "removed" &&
      !s.account_of &&
      s.transport.kind === "http" &&
      s.transport.url.replace(/\/$/, "") === atria.url,
  );
  if (!server && !add) return null;
  return (
    <span className="flex flex-wrap items-center gap-2">
      <Button
        aria-description={t("Ad research in chat")}
        size="sm"
        onClick={() => (server ? openPanel("mcp", server.id) : set(true))}
      >
        {server ? t("Manage Atria") : t("Connect Atria")}
      </Button>
      {open && <Add initial={atria} onClose={() => set(false)} />}
    </span>
  );
}
