import { WordCut } from "./word-cut";
import { CompareCuts } from "./compare-cuts";
import { AssetActions, Download, Player } from "./assets";
import { AddFiles } from "./imports";
import { FormatStudy } from "./format-study";
import { Studio } from "./studio";
import { ChevronDown } from "lucide-react";
import { useRef, useState } from "react";
import type { AssetKind, Asset, Generation, ProjectSummary } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Empty,
  ErrorNote,
  Input,
  Select,
  List,
  Menu,
  Load,
  Page,
  Row,
  Section,
  Segmented,
  StateLabel,
  bytes,
  duration,
  toast,
} from "@/kit";
import { go, useQueryValue } from "@/shell/router";
import { Posts, WriteButton } from "../social/screen";
import { useCan } from "@/shell/role";
import { Brands } from "./brand";
import { BriefForm } from "./campaign";
import { MakeWithAi, CopyGeneration } from "./generate";
import { EditPicture } from "./picture";
import { VideoForm } from "./video";
import { WalkthroughForm } from "./walkthrough";
import { TOPICS, Thumb, kindWord, projectKind } from "./common";
import { DesignForm } from "./templates";
import { GenerationPrice, PriceActions, Spend } from "./spend";
import { generationWords, projectWords } from "./words";

type View = "studio" | "library" | "projects" | "brand" | "generations" | "posts";

export default function ContentScreen() {
  const [view, setView] = useQueryValue("view");
  // Posts are the social piece's; the view is there only once the engine has it.
  const posting = useHas("social.month");
  const can = useCan();
  const studio =
    can("content.design_from_template") ||
    can("content.generate") ||
    can("content.project_save") ||
    can("content.video_create");
  const shown: View =
    view === "projects" || view === "generations" || view === "brand" || (view === "posts" && posting)
      ? view
      : view === "library" || !studio
        ? "library"
        : "studio";
  return (
    <Page
      title={t("Content")}
      width={shown === "library" || shown === "studio" ? "wide" : undefined}
      tools={
        <Segmented
          label={t("Show")}
          value={shown}
          className="h-auto! min-h-8 max-w-full flex-wrap [&_button]:px-1.5 sm:[&_button]:px-2.5"
          onChange={(v) => setView(v === "studio" ? null : v)}
          options={[
            ...(studio ? [{ value: "studio" as const, label: t("Studio") }] : []),
            { value: "library", label: t("Library") },
            { value: "projects", label: t("Projects") },
            { value: "brand", label: t("Brand") },
            { value: "generations", label: t("Generations") },
            ...(posting ? [{ value: "posts" as const, label: t("Posts") }] : []),
          ]}
        />
      }
      actions={
        shown === "studio" || shown === "library" ? (
          <>
            {shown === "studio" && <FormatStudy />}
            <AddFiles quiet={shown === "studio"} />
          </>
        ) : shown === "projects" ? (
          <MakeNew />
        ) : shown === "generations" ? (
          <MakeWithAi />
        ) : shown === "posts" ? (
          <WriteButton />
        ) : undefined
      }
    >
      {(shown === "studio" || shown === "library") && (
        <>
          {shown === "studio" && <Studio />}
          <Library key={shown} compact={shown === "studio"} />
        </>
      )}
      {shown === "projects" && <Projects />}
      {shown === "brand" && <Brands />}
      {shown === "generations" && <Generations />}
      {shown === "posts" && <Posts />}
    </Page>
  );
}

function Library({ compact }: { compact: boolean }) {
  const can = useCan();
  const [search, find] = useState("");
  const [kind, filter] = useState<AssetKind | "all">("all");
  const [archived, include] = useState(false);
  const [review, compare] = useState<string>();
  const [offset, page] = useState(0);
  const limit = 30;
  const assets = useOp(
    "content.assets",
    {
      tags: [],
      search: search.trim() || null,
      kind: kind === "all" ? null : kind,
      include_archived: archived,
      limit,
      offset,
    },
    { topics: TOPICS },
  );
  const canCompare = can("content.asset_get") && can("content.asset_link");
  if (
    !review &&
    compact &&
    !search &&
    !archived &&
    !offset &&
    kind === "all" &&
    !assets.data?.total &&
    !assets.error
  )
    return null;
  return (
    <>
      <div className="mb-4 flex flex-wrap items-center gap-3">
        <div className="min-w-40 flex-1">
          <Input
            aria-label={t("Search files and tags")}
            placeholder={t("Search files and tags")}
            value={search}
            onChange={(e) => {
              find(e.target.value);
              page(0);
            }}
          />
        </div>
        <div className="w-40">
          <Select
            label={t("File type")}
            value={kind}
            onChange={(v) => {
              filter(v as AssetKind | "all");
              page(0);
            }}
            options={[
              { value: "all", label: t("All files") },
              ...Object.entries(kindWord).map(([value, name]) => ({ value, label: t(name) })),
            ]}
          />
        </div>
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={archived}
            onChange={(e) => {
              include(e.target.checked);
              page(0);
            }}
          />
          {t("Include archived")}
        </label>
      </div>
      <Load
        query={assets}
        isEmpty={(l) => l.assets.length === 0}
        empty={
          <Empty
            action={
              !compact &&
              !offset &&
              !search &&
              kind === "all" &&
              can("content.design_from_template") && (
                <Button size="sm" onClick={() => go("/content")}>
                  {t("Make a poster without a photo")}
                </Button>
              )
            }
            title={
              offset || kind !== "all" || search ? t("No matching files") : t("Nothing in the library yet")
            }
          >
            {can("content.asset_import") &&
              t("Add a photo to crop it, resize it or put words on it. Your original stays untouched.")}
          </Empty>
        }
      >
        {(l) => (
          <Section title={t("Library")} aside={<span className="nums">{l.total}</span>}>
            <ul className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5">
              {l.assets.map((a) => (
                <li key={a.id} className="min-w-0">
                  <Thumb asset={a} />
                  <p className="mt-1.5 truncate text-sm font-medium text-fg" title={a.name}>
                    {a.name}
                  </p>
                  <p className="truncate text-xs text-mute">
                    {about(a)}
                    {a.provenance.origin === "generated" && ` · ${t("Generated")}`}
                  </p>
                  <div className="flex flex-wrap gap-1">
                    {a.state === "active" && <EditPicture asset={a} />}
                    {a.state === "active" && a.kind === "video" && <CutRecording asset={a} />}
                    {a.state === "active" && a.kind === "video" && canCompare && (
                      <Button
                        size="sm"
                        kind="ghost"
                        aria-label={t("Compare {name}", { name: a.name })}
                        onClick={() => compare(a.id)}
                      >
                        {t("Compare")}
                      </Button>
                    )}
                    <AssetActions asset={a} />
                  </div>
                </li>
              ))}
            </ul>
          </Section>
        )}
      </Load>
      {review && canCompare && <CompareCuts first={review} close={() => compare(undefined)} />}
      <div className="flex justify-between gap-3">
        {offset > 0 && <Button onClick={() => page(Math.max(0, offset - limit))}>{t("Previous")}</Button>}
        {assets.data && offset + limit < assets.data.total && (
          <Button onClick={() => page(offset + limit)}>{t("Next")}</Button>
        )}
      </div>
    </>
  );
}

function about(a: Asset): string {
  const parts = [t(kindWord[a.kind])];
  if (a.width && a.height) parts.push(`${a.width} × ${a.height}`);
  if (a.duration_ms) parts.push(duration(a.duration_ms));
  parts.push(bytes(a.size));
  return parts.join(" · ");
}
function Projects() {
  const projects = useOp("content.projects", {}, { topics: TOPICS });
  return (
    <Load
      query={projects}
      empty={
        <Empty title={t("No designs or videos yet")}>
          {t("Start a design from a template, or ask Chausar for a reel or a campaign in chat.")}
        </Empty>
      }
    >
      {(list) => (
        <List>
          {list.map((p) => (
            <ProjectRow key={p.id} p={p} />
          ))}
        </List>
      )}
    </Load>
  );
}

const exportAs: Partial<Record<ProjectSummary["kind"], "png" | "mp4">> = {
  image: "png",
  design: "png",
  video: "mp4",
  walkthrough: "mp4",
};

function Preview({ id }: { id: string }) {
  const a = useOp("content.asset_get", { id });
  return a.data ? <Thumb asset={a.data.asset} small /> : <div className="size-10 rounded-md bg-inner" />;
}

function ProjectRow({ p }: { p: ProjectSummary }) {
  const render = useAction("content.render", {
    onSuccess: () => toast(t("Exporting {title}", { title: p.title })),
  });
  const format = exportAs[p.kind];
  return (
    <Row
      lead={
        p.preview_asset_id ? (
          <Preview id={p.preview_asset_id} />
        ) : (
          <div className="size-10 rounded-md bg-inner" />
        )
      }
      title={p.title}
      sub={`${t(projectKind[p.kind])} · ${t("Version {n}", { n: p.version })}`}
      meta={<StateLabel state={p.state} words={projectWords} />}
      onOpen={() => go(`/content/projects/${p.id}`)}
      actions={
        format && p.state !== "archived" ? (
          <Button
            size="sm"
            busy={render.isPending}
            onClick={() => render.mutate({ project_id: p.id, format })}
          >
            {t("Export")}
          </Button>
        ) : undefined
      }
    />
  );
}
function Generations() {
  const list = useOp("content.generations", {}, { topics: [...TOPICS, "content_generations"] });
  return (
    <>
      <Spend />
      <Load query={list} empty={<Empty title={t("Nothing generated yet")} />}>
        {(items) => (
          <List>
            {items.map((g) => (
              <GenerationRow key={g.id} g={g} />
            ))}
          </List>
        )}
      </Load>
    </>
  );
}

function GenerationRow({ g }: { g: Generation }) {
  const cancel = useAction("content.generation_cancel", { quiet: true });
  const resume = useAction("content.generation_resume", { quiet: true });
  const can = useCan();
  const supported = useHas("content.generation_resume");
  const open = g.state === "queued" || g.state === "submitted" || g.state === "dispatching";
  const remote = g.quote.paid;
  const restart = g.state === "paused" && g.can_resume && supported && can("content.generation_resume");
  const message = remote
    ? open
      ? t("Stopping checks does not cancel the provider’s work or guarantee a refund.")
      : g.state === "stopping"
        ? t("Waiting for the original response. You may still be charged. Don’t order again.")
        : g.state === "paused"
          ? g.can_resume
            ? t(
                "The provider may still finish and charge. Checking this job again won’t place another order.",
              )
            : t("Check the original provider account. This workspace cannot reconnect to that job.")
          : g.state === "uncertain" || g.state === "cancelled"
            ? t("Check the provider for a result and any charges before ordering again.")
            : undefined
    : undefined;
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 py-4">
      <div className="min-w-40 flex-1">
        <p className="line-clamp-2 font-medium wrap-anywhere">{g.prompt}</p>
        <p className="text-sm text-fg2 wrap-anywhere">
          {g.provider} · {g.model}
        </p>
        {g.provider_job_id && (
          <div className="mt-1 flex flex-wrap items-baseline gap-x-1.5 text-xs text-fg2">
            <span>{t("Provider job")}</span>
            <code dir="ltr" className="select-all wrap-anywhere">
              {g.provider_job_id}
            </code>
          </div>
        )}
      </div>
      <GenerationPrice g={g} />
      <StateLabel state={g.state} words={generationWords} />
      <div className="flex flex-wrap gap-1.5 narrow:w-full">
        <PriceActions g={g} />
        {g.state === "done" && g.asset_ids.length > 0 && <CopyGeneration id={g.id} />}
        {open && can("content.generation_cancel") && (
          <Button size="sm" kind="ghost" busy={cancel.isPending} onClick={() => cancel.mutate({ id: g.id })}>
            {remote ? t("Stop waiting") : t("Cancel")}
          </Button>
        )}
        {restart && (
          <Button size="sm" busy={resume.isPending} onClick={() => resume.mutate({ id: g.id })}>
            {t("Resume checks")}
          </Button>
        )}
        {g.asset_ids.length > 0 && <Outputs key={g.id} ids={g.asset_ids} />}
      </div>
      {(message || g.error) && (
        <div className="w-full space-y-1 rounded-lg bg-inner px-3 py-2 text-sm text-fg2 wrap-anywhere">
          {g.error && <p>{said(g.error)}</p>}
          {message && <p>{message}</p>}
        </div>
      )}
      {open && cancel.error && <ErrorNote error={cancel.error} />}
      {restart && resume.error && <ErrorNote error={resume.error} />}
    </li>
  );
}

function CutRecording({ asset }: { asset: Asset }) {
  const [open, show] = useState<"video" | "words">();
  const can = useCan();
  const edit = can("content.video_create") && can("content.asset_get") && can("content.project_get");
  return (
    <>
      {edit && (
        <Button kind="ghost" size="sm" onClick={() => show("video")}>
          {t("Edit video")}
        </Button>
      )}
      {can("content.project_save") && (
        <Button kind="ghost" size="sm" onClick={() => show("words")}>
          {t("Cut from words")}
        </Button>
      )}
      {open === "words" && <WordCut asset={asset} onClose={() => show(undefined)} />}
      {open === "video" && edit && <VideoForm initial={asset} onClose={() => show(undefined)} />}
    </>
  );
}
type Making = "cut" | "design" | "campaign" | "video" | "walkthrough";

/** One button for making something new, so the bar fits a phone. */
function MakeNew() {
  const can = useCan();
  const [making, setMaking] = useState<Making | null>(null);
  // The menu item that opened a form is gone when it closes; focus goes back to the New button.
  const trigger = useRef<HTMLButtonElement>(null);
  const items = [
    { op: "content.design_from_template", label: t("Design from a template"), making: "design" },
    { op: "content.project_save", label: t("Campaign"), making: "campaign" },
    { op: "content.video_create", label: t("Video editor"), making: "video" },
    { op: "content.project_save", label: t("Cut from words"), making: "cut" },
    { op: "content.project_save", label: t("Walkthrough"), making: "walkthrough" },
  ] as const;
  const open = items.filter((i) => can(i.op));
  if (!open.length) return null;
  const close = () => {
    setMaking(null);
  };
  return (
    <>
      <Menu
        label={t("New")}
        trigger={
          <Button kind="primary" ref={trigger}>
            {t("New")}
            <ChevronDown size={14} aria-hidden />
          </Button>
        }
        items={open.map((i) => ({ label: i.label, onSelect: () => setMaking(i.making) }))}
      />
      {making === "design" && <DesignForm onClose={close} returnTo={trigger} />}
      {making === "campaign" && <BriefForm onClose={close} returnTo={trigger} />}
      {making === "cut" && <WordCut onClose={close} />}
      {making === "video" && <VideoForm onClose={close} returnTo={trigger} />}
      {making === "walkthrough" && <WalkthroughForm onClose={close} returnTo={trigger} />}
    </>
  );
}

function Outputs({ ids }: { ids: string[] }) {
  const [open, set] = useState(false);
  return (
    <>
      <Button size="sm" onClick={() => set(true)}>
        {t("Open results")}
      </Button>
      {open && (
        <Dialog open title={t("Generated files")} onOpenChange={set}>
          <div className="space-y-5">
            {[...new Set(ids)].map((id) => (
              <GeneratedFile key={id} id={id} />
            ))}
          </div>
        </Dialog>
      )}
    </>
  );
}

function GeneratedFile({ id }: { id: string }) {
  const a = useOp("content.asset_get", { id }, { topics: TOPICS });
  const can = useCan();
  return (
    <Load query={a}>
      {({ asset }) => (
        <div className="space-y-2">
          {can("content.asset_link") && ["image", "video", "audio"].includes(asset.kind) && (
            <Player asset={asset} />
          )}
          <div className="flex flex-wrap items-center gap-2">
            <span className="mr-auto text-sm font-medium break-all">{asset.name}</span>
            <Download id={id} name={asset.name} />
          </div>
        </div>
      )}
    </Load>
  );
}
