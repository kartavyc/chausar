import { WordCut } from "./word-cut";
import { CompareCuts } from "./compare-cuts";
import { AssetActions } from "./assets";
import { AddFiles } from "./imports";
import { ContentNavigation, useContentView } from "./navigation";
import { ProjectPreview } from "./starts";
import { Studio } from "./studio";
import { ChevronDown } from "lucide-react";
import { useRef, useState } from "react";
import type { AssetKind, Asset, ProjectSummary } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  Input,
  Select,
  List,
  Menu,
  Load,
  Page,
  Row,
  Section,
  StateLabel,
  bytes,
  duration,
  toast,
} from "@/kit";
import { go } from "@/shell/router";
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
import { GenerationDetails } from "./generation-details";
import { Spend } from "./spend";
import { projectWords } from "./words";

export default function ContentScreen() {
  const navigation = useContentView();
  const { shown } = navigation;
  return (
    <Page
      title={t("Content")}
      width={shown === "studio" || shown === "library" || shown === "posts" ? "wide" : undefined}
      tools={<ContentNavigation {...navigation} />}
      actions={
        shown === "studio" || shown === "library" ? (
          <AddFiles quiet={shown === "studio"} />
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
          {shown === "studio" && <Studio access={navigation.access} />}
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
  const limit = compact ? 5 : 30;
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

function ProjectRow({ p }: { p: ProjectSummary }) {
  const can = useCan();
  const render = useAction("content.render", {
    onSuccess: () => toast(t("Exporting {title}", { title: p.title })),
  });
  const format = exportAs[p.kind];
  return (
    <Row
      lead={<ProjectPreview project={p} />}
      title={p.title}
      sub={`${t(projectKind[p.kind])} · ${t("Version {n}", { n: p.version })}`}
      meta={<StateLabel state={p.state} words={projectWords} />}
      onOpen={can("content.project_get") ? () => go(`/content/projects/${p.id}`) : undefined}
      actions={
        format && can("content.render") && p.state !== "archived" ? (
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
              <li key={g.id}>
                <GenerationDetails g={g}>
                  {g.state === "done" && g.asset_ids.length > 0 && <CopyGeneration id={g.id} />}
                </GenerationDetails>
              </li>
            ))}
          </List>
        )}
      </Load>
    </>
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
