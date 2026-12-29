/** Only visible, saved values cross into a dedicated, query-free dashboard. The
 * dashboard engine owns the frozen page, link, passcode, expiry and revocation. */
import type { AppBlock, AppBlueprint, AppState } from "./model";
import { computeMetricValue, interpolateText, scanBlueprintSafety } from "./model";
import type { Dashboard, Event, File, Input, Version, Widget } from "@/contracts";
import { EngineError, type useCall } from "@/engine";
import { t } from "@/i18n";

type Call = ReturnType<typeof useCall>;
export type Source = { app: File; metadata: File };
type Build = Pick<File, "version" | "sha256">;

function visibleValue(block: AppBlock, state: AppState): string | null {
  if (block.type === "action_button" || block.type === "text_input") return null;
  if (block.type === "note") return interpolateText(block.text, state);
  if (block.type === "metric") return computeMetricValue(block, state);
  const value = state[block.stateKey];
  switch (block.type) {
    case "counter":
      return String(typeof value === "number" ? value : 0);
    case "toggle":
      return value ? t("Yes") : t("No");
    case "choice":
      return block.options.find((o) => o.value === value)?.label ?? block.options[0]?.label ?? "";
    case "checklist": {
      const filter = block.filterKey && state[block.filterKey];
      const items = Array.isArray(value) ? value : [];
      return (
        items
          .filter((item) => (filter === "open" ? !item.done : filter === "done" ? item.done : true))
          .map((item) => (item.done ? "☑ " : "☐ ") + item.label)
          .join(" · ") ||
        block.emptyText ||
        t("No items yet.")
      );
    }
  }
}

const pageId = (app: File) => "app_studio_" + app.id;

// A note belongs to a dashboard revision, never to the public page. A cancelled
// update can leave a newer dashboard draft than the one readers actually have.
function sourceOf(version?: Version): Build | null {
  const match = version?.actor === "owner" && version.note?.match(/^App Studio · v(\d+) · ([a-f0-9]{64})$/);
  return match ? { version: Number(match[1]), sha256: match[2]! } : null;
}

export function snapshot(app: File, bp: AppBlueprint, workspace: string): Input<"dashboards.save"> | null {
  if (app.draft || app.withheld != null || app.state !== "live" || scanBlueprintSafety(bp).length)
    return null;
  // A short value can still be a credential when its field identifies it as one.
  const privateField =
    /password|passcode|api[_ -]?key|(?:access|refresh|auth)[_ -]?token|secret|private[_ -]?key/i;
  if (Object.keys(bp.initialState).some((key) => privateField.test(key))) return null;
  // A metric or template must not turn a saved input or an orphaned string into public text.
  const inputs = new Set(bp.blocks.filter((b) => b.type === "text_input").map((b) => b.stateKey));
  const choices = new Set(bp.blocks.filter((b) => b.type === "choice").map((b) => b.stateKey));
  const state: AppState = Object.fromEntries(
    Object.entries(bp.initialState).filter(
      ([key, value]) => !inputs.has(key) && (typeof value !== "string" || choices.has(key)),
    ),
  );
  const notes = { ...state };
  for (const b of bp.blocks) {
    if (b.type === "choice" && Object.hasOwn(state, b.stateKey)) {
      notes[b.stateKey] = b.options.find((o) => o.value === state[b.stateKey])?.label ?? "";
    }
  }
  const widgets: Widget[] = [];
  for (const block of bp.blocks) {
    if (
      block.type === "note" &&
      Array.from(block.text.matchAll(/\{\{(\w+)\}\}/g)).some((m) => !Object.hasOwn(state, m[1]!))
    )
      return null;
    if (block.type === "metric" && !Object.hasOwn(state, block.stateKey)) return null;
    const text = visibleValue(block, block.type === "note" ? notes : state);
    if (text === null) continue;
    if (block.label && privateField.test(block.label)) return null;
    widgets.push({
      id: "field_" + widgets.length,
      kind: "text",
      title: block.label?.trim() || t("Note"),
      options: { text },
      layout: { x: 0, y: widgets.length * 3, w: 12, h: 3 },
    });
  }
  if (!widgets.length) return null;
  // Scan again after interpolation and metric formatting. This also covers
  // prefixes, empty messages and the workspace name printed by the renderer.
  const visible = [
    workspace,
    bp.title,
    bp.subtitle,
    ...widgets.flatMap((w) => [w.title, String(w.options?.text)]),
  ].join("\n");
  if (
    visible.length > 64000 ||
    scanBlueprintSafety({ ...bp, title: visible, blocks: [], initialState: {} }).length ||
    /<\/?[a-z][^>]*>|\b(?:password|passcode|api[_ -]?key|access[_ -]?token|secret)\s*[:=]\s*\S|\b(?:AKIA[A-Z0-9]{16}|github_pat_\w{20,}|xox[baprs]-[\w-]+)\b/i.test(
      visible,
    )
  )
    return null;
  return {
    title: bp.title,
    pages: [{ id: pageId(app), title: bp.subtitle.trim() || bp.title, widgets }],
    note: `App Studio · v${app.version} · ${app.sha256}`,
  };
}

function publishedBuild(events: Event[], versions: Version[]): Build | null {
  // activity.list is newest first. Initial publications have no version in
  // their event, so use the last save *before* publication, never a later one.
  const index = events.findIndex((e) => e.kind === "published" || e.kind === "unpublished");
  if (events[index]?.kind !== "published") return null;
  const saved = events.slice(index + 1).find((e) => e.kind === "updated" || e.kind === "created");
  const version =
    (events[index].data as { version?: number })?.version ?? (saved?.data as { version?: number })?.version;
  return sourceOf(versions.find((v) => v.version === version));
}

export async function shareStatus(call: Call, app: File) {
  const boards = (await call("dashboards.list", {})).filter(
    (d) => d.created_by === "owner" && d.pages.some((p) => p.id === pageId(app)),
  );
  const board = boards[0];
  if (!board || boards.length !== 1) return { board: null, managed: !board, build: null };
  const versions = await call("dashboards.versions", { id: board.id });
  const managed =
    !board.restricted &&
    board.pages.length === 1 &&
    board.pages[0]?.widgets?.every((w) => w.kind === "text" && w.query == null) &&
    !!sourceOf(versions.find((v) => v.version === board.version)) &&
    (!board.published || !!board.protected_until);
  // Missing history means unknown freshness. Keep stop sharing available.
  const events = board.published
    ? await call("activity.list", { entity_id: board.id, topics: ["dashboards"], limit: 100 }).catch(() => [])
    : [];
  const build = publishedBuild(
    events.filter((e) => e.workspace_id === app.workspace_id && e.entity_id === board.id),
    versions,
  );
  return { board, managed, build };
}

function changed(): never {
  throw new EngineError({
    code: "conflict",
    message: t("The app or its link changed. Reload the project and review it again."),
  });
}

export function sameFile(current: File, seen: File) {
  return (
    current.state === "live" &&
    !current.draft &&
    current.withheld == null &&
    current.workspace_id === seen.workspace_id &&
    current.id === seen.id &&
    current.version === seen.version &&
    current.sha256 === seen.sha256
  );
}

async function checkSource(call: Call, source: Source) {
  const [me, app, meta] = await Promise.all([
    call("people.me", {}),
    call("files.get", { path: source.app.path }),
    call("files.get", { path: source.metadata.path }),
  ]);
  if (!me.host_owner || !sameFile(app, source.app) || !sameFile(meta, source.metadata)) changed();
}

async function checkBoard(call: Call, seen: Dashboard) {
  const board = await call("dashboards.get", { id: seen.id });
  if (
    board.id !== seen.id ||
    board.version !== seen.version ||
    board.published !== seen.published ||
    board.protected_until !== seen.protected_until ||
    board.restricted
  )
    changed();
}

export type ShareReview = { board: Dashboard; html: string; content: string };

export async function reviewSnapshot(
  call: Call,
  source: Source,
  doc: Input<"dashboards.save">,
  previous: Dashboard | null,
): Promise<ShareReview> {
  await checkSource(call, source);
  const state = await shareStatus(call, source.app);
  if (
    !state.managed ||
    state.board?.id !== previous?.id ||
    state.board?.version !== previous?.version ||
    state.board?.published !== previous?.published ||
    state.board?.protected_until !== previous?.protected_until
  )
    changed();
  const board = await call("dashboards.save", { ...doc, id: previous?.id, version: previous?.version });
  if (
    board.published !== !!previous?.published ||
    (board.protected_until ?? null) !== (previous?.protected_until ?? null)
  )
    changed();
  const id = board.id;
  let preview;
  if (board.published) {
    preview = await call("dashboards.update_link_preview", { id });
    if (preview.version !== board.version || preview.expires_at !== board.protected_until) changed();
  } else {
    preview = await call("dashboards.publish_preview", { id, protection: "week" });
    if (preview.protection !== "week") changed();
  }
  // Reject even a concurrent edit that landed between save and preview.
  await checkBoard(call, board);
  return { board, html: preview.html, content: preview.content };
}

export async function publishSnapshot(call: Call, source: Source, review: ShareReview) {
  await checkSource(call, source);
  await checkBoard(call, review.board);
  const input = { id: review.board.id, content: review.content };
  if (review.board.published) {
    await call("dashboards.update_link", input);
    return null;
  }
  return call("dashboards.publish", { ...input, protection: "week" });
}

export async function stopSnapshot(call: Call, board: Dashboard) {
  if (!board.published || !(await call("people.me", {})).host_owner) changed();
  await checkBoard(call, board);
  await call("dashboards.unpublish", { id: board.id });
}
