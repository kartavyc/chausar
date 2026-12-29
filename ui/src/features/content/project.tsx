import { said } from "@/i18n/said";
import { ExportReview, RenderProgress, VideoFiles } from "./video-export";
import { Retry } from "./export-set";
/**
 * One piece of work: where it stands in review, what it is made of, the files made from it, and its
 * history. Each kind brings its own editor.
 */
import { lazy, type ReactNode, Suspense, useState } from "react";
import type { ContentProject, RenderFormat } from "@/contracts";
import { useAction, useOp, usePatch } from "@/engine";
import { language, t } from "@/i18n";
import { rightsHi } from "./rights-hi";
import {
  Button,
  ErrorNote,
  Field,
  List,
  Load,
  Page,
  Row,
  Section,
  Select,
  StateLabel,
  toast,
  when,
} from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { ReviewBar, ThumbOf, TOPICS, projectKind } from "./common";
import { Download } from "./assets";
import { useDraftId } from "./draft";
import { renderWords } from "./words";

const DesignBody = lazy(() => import("./design"));
const CampaignBody = lazy(() => import("./campaign"));
const PictureBody = lazy(() => import("./picture"));
const VideoBody = lazy(() => import("./video"));
const WalkthroughBody = lazy(() => import("./walkthrough"));

export default function ProjectScreen({ params }: ScreenProps) {
  const draftKey = useDraftId(params.id!);
  const [editing, setEditing] = useState(false);
  const q = useOp("content.project_get", { id: params.id! }, { topics: TOPICS });
  const dirty = editing && q.data?.kind === "design";
  return (
    <Page
      title={q.data?.title ?? t("Content")}
      width="wide"
      up={{ to: "/content?view=projects", label: t("Projects") }}
    >
      <Load query={q}>
        {(p) =>
          p.kind === "walkthrough"
            ? draftKey && (
                <Suspense>
                  <WalkthroughBody key={draftKey} project={p} draftKey={draftKey} refresh={q.refetch}>
                    {projectContents}
                  </WalkthroughBody>
                </Suspense>
              )
            : projectContents(
                p,
                dirty ? t("Save your changes before review or export.") : null,
                <Suspense>
                  {p.kind === "design" && draftKey && (
                    <DesignBody
                      key={draftKey + ":" + p.version}
                      p={p}
                      draftKey={draftKey}
                      onDirty={setEditing}
                    />
                  )}
                  {p.kind === "campaign" && <CampaignBody p={p} />}
                  {p.kind === "image" && <PictureBody p={p} />}
                  {p.kind === "video" && <VideoBody p={p} />}
                </Suspense>,
              )
        }
      </Load>
    </Page>
  );
}

// The editor and every action on the saved version must agree in the same render,
// including the first frame after recovering a draft or receiving a save response.
function projectContents(p: ContentProject, blocked: string | null, editor: ReactNode) {
  return (
    <>
      <p className="mb-3 text-sm text-mute">
        {t(projectKind[p.kind])} · {t("Version {n}", { n: p.version })}
      </p>
      <div className="mb-8">
        {blocked ? (
          <p className="text-sm text-fg2" role="status">
            {blocked}
          </p>
        ) : (
          <ProjectReview key={p.version} p={p} />
        )}
      </div>
      {editor}
      {p.kind !== "campaign" && <Files key={p.id} p={p} dirty={!!blocked} />}
      <History key={`history:${p.id}`} p={p} dirty={!!blocked} />
    </>
  );
}

function ProjectReview({ p }: { p: ContentProject }) {
  const check = p.kind === "design" && !!p.parent_id;
  const parent = useOp("content.project_get", { id: p.parent_id ?? "" }, { topics: TOPICS, enabled: check });
  const carousel = (doc: ContentProject) =>
    doc.kind === "campaign" && !!(doc.body as { carousel?: unknown })?.carousel;
  if (check && parent.isPending) return null;
  if (check && parent.data && carousel(parent.data)) {
    const pieces = (parent.data.body as { pieces?: { projects?: Record<string, string> }[] }).pieces;
    if (pieces?.some((piece) => Object.values(piece.projects ?? {}).includes(p.id))) {
      return (
        <div className="flex flex-wrap items-center gap-3">
          <Button size="sm" onClick={() => go("/content/projects/" + p.parent_id)}>
            {t("Back to carousel")}
          </Button>
          <p className="text-sm text-fg2">
            {t("Review the finished slide in the carousel after saving your edits.")}
          </p>
        </div>
      );
    }
  }
  return <ReviewBar p={p} collection={carousel(p)} />;
}

const FORMATS: Record<ContentProject["kind"], RenderFormat[]> = {
  design: ["png", "jpeg", "webp", "pdf"],
  image: ["png", "jpeg", "webp", "pdf"],
  video: ["mp4"],
  walkthrough: ["mp4"],
  campaign: [],
};

/** The files made from it, and making another. */
export function Files({ p, dirty = false }: { p: ContentProject; dirty?: boolean }) {
  const can = useCan();
  const renders = useOp("content.renders", { id: p.id }, { topics: TOPICS });
  const presets = useOp("content.presets", {}, { topics: TOPICS });
  const formats = FORMATS[p.kind];
  const [format, setFormat] = useState<RenderFormat>(formats[0] ?? "png");
  const [preset, setPreset] = useState("as-is");
  const render = useAction("content.render", {
    quiet: true,
    onSuccess: () => toast({ title: t("Making the file"), tone: "done" }),
  });
  const cancel = useAction("content.render_cancel", { quiet: true });
  const video = format === "mp4";
  return (
    <Section title={t("Files made from it")}>
      {can("content.render") && formats.length > 0 && (
        <div className="mb-4 flex flex-wrap items-end gap-2">
          <Field label={t("Kind of file")}>
            <Select
              value={format}
              onChange={(v) => setFormat(v as RenderFormat)}
              options={formats.map((f) => ({ value: f, label: f.toUpperCase() }))}
            />
          </Field>
          <Field label={t("Size")}>
            <Select
              value={preset}
              onChange={setPreset}
              options={[
                { value: "as-is", label: t("As it is") },
                ...(presets.data ?? [])
                  .filter((x) => x.media === "both" || x.media === (video ? "video" : "image"))
                  .map((x) => ({ value: x.id, label: `${x.title} · ${x.width} × ${x.height}` })),
              ]}
            />
          </Field>
          {p.kind === "video" && (
            <ExportReview
              key={[p.id, p.version, preset].join("/")}
              id={p.id}
              version={p.version}
              preset={preset === "as-is" ? undefined : preset}
            />
          )}
          <Button
            why={dirty && t("Save your changes before review or export.")}
            busy={render.isPending}
            onClick={() =>
              render.mutate({
                project_id: p.id,
                version: p.version,
                format,
                preset: preset === "as-is" ? null : preset,
              })
            }
          >
            {t("Make a file")}
          </Button>
        </div>
      )}
      {render.error && <ErrorNote error={render.error} />}
      {cancel.error && <ErrorNote error={cancel.error} />}
      <Load query={renders} empty={<p className="text-mute">{t("None yet")}</p>}>
        {(list) => (
          <List>
            {list.map((r) => (
              <Row
                showActions
                key={r.id}
                stack
                lead={
                  r.asset_id ? (
                    <ThumbOf id={r.asset_id} small />
                  ) : (
                    <div className="size-10 rounded-md bg-inner" />
                  )
                }
                title={`${r.format.toUpperCase()}${r.preset ? ` · ${r.preset}` : ""}${r.variant ? ` · ${r.variant}` : ""}`}
                sub={
                  r.error ? (
                    language() === "hi" ? (
                      rightsHi(said(r.error))
                    ) : (
                      r.error
                    )
                  ) : (
                    <>
                      {t("Version {n}", { n: r.project_version })}
                      {r.state === "rendering" && (
                        <>
                          {" "}
                          · <RenderProgress r={r} />
                        </>
                      )}
                    </>
                  )
                }
                meta={
                  <>
                    <span className="text-sm text-mute">{when(r.updated_at)}</span>
                    <StateLabel state={r.state} words={renderWords} />
                  </>
                }
                actions={
                  r.state === "done" && r.asset_id ? (
                    r.format === "mp4" ? (
                      <VideoFiles r={r} />
                    ) : (
                      <Download id={r.asset_id} />
                    )
                  ) : r.state === "failed" && can("content.render_retry") ? (
                    <Retry id={r.id} />
                  ) : (
                    (r.state === "queued" || r.state === "rendering") &&
                    can("content.render_cancel") && (
                      <Button size="sm" kind="ghost" onClick={() => cancel.mutate({ id: r.id })}>
                        {t("Stop")}
                      </Button>
                    )
                  )
                }
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

function History({ p, dirty }: { p: ContentProject; dirty: boolean }) {
  const can = useCan();
  const [limit, more] = useState(12);
  const q = useOp("content.project_versions", { id: p.id }, { topics: TOPICS });
  const patch = usePatch();
  const restore = useAction("content.project_restore", {
    quiet: true,
    onSuccess: (saved) => {
      patch("content.project_get", { id: saved.id }, (old) => (old.version < saved.version ? saved : old));
      toast({ title: t("The earlier version is back, as a new version"), tone: "done" });
    },
  });
  return (
    <Section title={t("Versions")}>
      <Load query={q}>
        {(list) => (
          <List>
            {list
              .toSorted((a, b) => b.version - a.version)
              .slice(0, limit)
              .map((v) => (
                <Row
                  showActions
                  key={v.version}
                  title={t("Version {n}", { n: v.version })}
                  sub={[v.note, v.by].filter(Boolean).join(" · ")}
                  meta={<span className="text-sm text-mute">{when(v.at)}</span>}
                  actions={
                    v.version !== p.version && (
                      <>
                        {p.kind === "video" && <ExportReview id={p.id} version={v.version} historical />}
                        {can("content.project_restore") && (
                          <Button
                            size="sm"
                            kind="ghost"
                            why={dirty && t("Save your changes before restoring a version.")}
                            busy={restore.isPending}
                            onClick={() =>
                              restore.mutate({ id: p.id, version: v.version, expected_version: p.version })
                            }
                          >
                            {t("Go back to this")}
                          </Button>
                        )}
                      </>
                    )
                  }
                />
              ))}
            {list.length > limit && (
              <li>
                <Button size="sm" kind="ghost" onClick={() => more(limit + 12)}>
                  {t("Show more")}
                </Button>
              </li>
            )}
          </List>
        )}
      </Load>
      {restore.error && <ErrorNote error={restore.error} />}
    </Section>
  );
}
