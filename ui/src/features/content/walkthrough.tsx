/**
 * A property walkthrough: rooms with their photos, which ones were virtually staged, and the page
 * made from it once it is approved and every photo may be used on the web. Looking around a room
 * and the spots that lead between rooms are in `hotspots.tsx`.
 */
import { Eye } from "lucide-react";
import { hashKey } from "@tanstack/react-query";
import { type ReactNode, type RefObject, useEffect, useState } from "react";
import type { ContentProject } from "@/contracts";
import { useAction, useOp, usePatch } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, confirm, Dialog, ErrorNote, Field, Input, Section, toast } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Pick, ThumbOf, TOPICS } from "./common";
import { Download } from "./assets";
import { readDraft, writeDraft } from "./draft";
import { Tour, type TourSnapshot, type Body } from "./tour";
import { LookingAround, type Room, type Spot } from "./hotspots";

export function WalkthroughForm({
  onClose,
  returnTo,
}: {
  onClose: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const [property, setProperty] = useState("");
  const [area, setArea] = useState("");
  const [price, setPrice] = useState("");
  const [rooms, setRooms] = useState<Room[]>([{ id: "r1", name: "", photos: [] }]);
  const save = useAction("content.project_save", {
    quiet: true,
    onSuccess: (p) => {
      onClose();
      go(`/content/projects/${p.id}`);
    },
  });
  const room = (i: number, r: Partial<Room>) => setRooms(rooms.map((x, j) => (j === i ? { ...x, ...r } : x)));
  const ready = rooms.filter((r) => r.name.trim() && r.photos.length);
  return (
    <Dialog
      returnTo={returnTo}
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("New walkthrough")}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={
              !property.trim()
                ? t("Name the property first")
                : !ready.length && t("Give a room a name and a photo first")
            }
            onClick={() =>
              save.mutate({
                kind: "walkthrough",
                title: property.trim(),
                body: {
                  property: property.trim(),
                  area: area.trim() || null,
                  price: price.trim() || null,
                  rooms: ready.map((r) => ({ ...r, name: r.name.trim() })),
                },
              })
            }
          >
            {t("Make the walkthrough")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("Property")}>
          <Input value={property} onChange={(e) => setProperty(e.target.value)} />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("Area")} optional hint={t("The neighbourhood only, never the full address.")}>
            <Input value={area} onChange={(e) => setArea(e.target.value)} />
          </Field>
          <Field label={t("Price")} optional>
            <Input value={price} onChange={(e) => setPrice(e.target.value)} />
          </Field>
        </div>
        {rooms.map((r, i) => (
          <fieldset key={r.id} className="flex flex-col gap-3 border-t border-line pt-3">
            <legend className="sr-only">{t("Room {n}", { n: i + 1 })}</legend>
            <Field label={t("Room {n}", { n: i + 1 })}>
              <Input value={r.name} onChange={(e) => room(i, { name: e.target.value })} />
            </Field>
            <Pick label={t("Its photos")} chosen={r.photos} onChange={(photos) => room(i, { photos })} />
          </fieldset>
        ))}
        <div>
          <Button
            size="sm"
            onClick={() => setRooms([...rooms, { id: `r${rooms.length + 1}`, name: "", photos: [] }])}
          >
            {t("Add a room")}
          </Button>
        </div>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

type Draft = Pick<ContentProject, "version" | "title" | "brand_id"> & { body: Body; recovered?: boolean };

// Rust defaults missing lists and labels. Adding and then removing the first
// spot should return to the saved tour even if it did not have a hotspots key.
function tourKey(body: Body) {
  return hashKey([
    {
      ...body,
      rooms: (body.rooms ?? []).map((room) => ({
        ...room,
        hotspots: (room.hotspots ?? []).map((s) => ({ ...s, label: s.label ?? null })),
      })),
    },
  ]);
}

function recover(key: string): Draft | null {
  const draft = readDraft<Draft>(key);
  if (
    !draft ||
    !Number.isInteger(draft.version) ||
    typeof draft.title !== "string" ||
    !Array.isArray(draft.body?.rooms) ||
    (draft.body.details != null &&
      (!Array.isArray(draft.body.details) || draft.body.details.some((d) => typeof d !== "string"))) ||
    [draft.body.property, draft.body.area, draft.body.price, draft.body.disclosure].some(
      (s) => s != null && typeof s !== "string",
    ) ||
    !draft.body.rooms.every(
      (room) =>
        room &&
        typeof room.id === "string" &&
        typeof room.name === "string" &&
        (room.note == null || typeof room.note === "string") &&
        (room.photos == null ||
          (Array.isArray(room.photos) && room.photos.every((id) => typeof id === "string"))) &&
        (room.panorama == null || typeof room.panorama === "string") &&
        (room.hotspots == null ||
          (Array.isArray(room.hotspots) &&
            room.hotspots.every(
              (spot) =>
                spot &&
                typeof spot.to === "string" &&
                Number.isFinite(spot.yaw) &&
                Number.isFinite(spot.pitch) &&
                (spot.label == null || typeof spot.label === "string"),
            ))),
    )
  )
    return null;
  return { ...draft, recovered: true };
}

export default function WalkthroughBody({
  project,
  draftKey,
  refresh,
  children,
}: {
  project: ContentProject;
  draftKey: string;
  refresh: () => void;
  children: (p: ContentProject, blocked: string | null, editor: ReactNode) => ReactNode;
}) {
  const can = useCan();
  const patch = usePatch();
  const [draft, setDraft] = useState(() => recover(draftKey));
  const [stored, setStored] = useState(true);
  const [committed, setCommitted] = useState<ContentProject | null>(null);
  // An event can arrive on either side of the write response. Never offer an
  // older version while waiting for the project query to catch up.
  const p = committed && committed.version > project.version ? committed : project;
  const save = useAction("content.project_save", { quiet: true });
  const saving = save.isPending;
  const body = draft?.body ?? (p.body as Body);
  const rooms = body.rooms ?? [];
  // The visitor can explore exactly what was open, even if a save or remote edit lands mid-tour.
  const [preview, setPreview] = useState<TourSnapshot | null>(null);
  const visit = (room: Room, spot?: Spot) =>
    setPreview({
      body,
      room,
      spot,
      version: draft?.version ?? p.version,
      draft: !!draft,
    });
  // Object keys can come back in a different order. Undoing all edits or
  // recovering an already committed save should leave no phantom draft.
  // A rejected write can also beat the refresh. Until the newer project
  // arrives, discarding or reverting must not reopen review of the stale one.
  const waiting =
    draft && (draft.version > p.version || (draft.version === p.version && save.error?.code === "conflict"));
  if (draft && !saving && !waiting && tourKey(draft.body) === tourKey(p.body as Body)) setDraft(null);
  const conflict = draft && !saving && draft.version < p.version;
  const blocked = saving
    ? t("Saving the walkthrough")
    : waiting
      ? t("Refresh to see the latest walkthrough.")
      : conflict
        ? t("Your draft is based on version {n}.", { n: draft.version })
        : draft
          ? t("Save your changes before review or export.")
          : null;
  useEffect(() => {
    const ok = writeDraft(draftKey, draft);
    if (ok !== stored) queueMicrotask(() => setStored(ok));
  }, [draftKey, draft, stored]);
  const change = (rooms: Room[]) => {
    const { version, title, brand_id } = draft ?? p;
    setDraft({ version, title, brand_id, body: { ...body, rooms } });
  };
  const store = () => {
    if (!draft || saving || waiting || !can("content.project_save")) return;
    save.mutate(
      conflict
        ? {
            kind: "walkthrough",
            title: t("{title} (copy)", { title: draft.title }),
            brand_id: draft.brand_id,
            parent_id: p.id,
            body: draft.body,
          }
        : { id: p.id, version: draft.version, body: draft.body },
      {
        // These callbacks only run while this project's editor is still mounted.
        onSuccess(saved) {
          if (saved.id !== p.id) {
            writeDraft(draftKey, null);
            toast({ title: t("Saved a separate copy"), tone: "done" });
            go("/content/projects/" + saved.id);
            return;
          }
          patch("content.project_get", { id: saved.id }, (old) =>
            old.version < saved.version ? saved : old,
          );
          setCommitted(saved);
          // Only this successful save can advance the base of edits made during
          // the request. An unrelated server update must leave them in conflict.
          setDraft((latest) => (!latest || latest === draft ? null : { ...latest, version: saved.version }));
          toast({ title: t("Walkthrough saved as version {n}", { n: saved.version }), tone: "done" });
        },
        onError: () => refresh(),
      },
    );
  };
  const discard = async () => {
    if (!draft || saving || waiting) return;
    if (
      await confirm({
        title: t("Discard this draft?"),
        about: t("The last saved walkthrough will stay."),
        action: t("Discard"),
      })
    ) {
      setDraft(null);
      save.reset();
    }
  };
  return children(
    p,
    blocked,
    <>
      <Section
        title={t("Rooms")}
        aside={
          rooms[0] && (
            <Button icon={Eye} size="sm" onClick={() => visit(rooms[0]!)}>
              {t("Preview tour")}
            </Button>
          )
        }
      >
        <p className="mb-3 text-sm text-fg2">{[body.area, body.price].filter(Boolean).join(" · ")}</p>
        <ol className="flex flex-col gap-4">
          {rooms.map((r) => (
            <li key={r.id}>
              <h3 className="mb-2 text-sm font-medium">{r.name}</h3>
              <ul className="grid grid-cols-3 gap-2 sm:grid-cols-6" aria-label={r.name}>
                {(r.photos ?? []).map((id) => (
                  <li key={id}>
                    <Photo id={id} />
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ol>
      </Section>
      <LookingAround
        visit={visit}
        rooms={rooms}
        onChange={change}
        locked={saving && !save.variables?.id}
        action={
          <Button
            size="sm"
            kind={draft ? "primary" : "plain"}
            busy={saving}
            why={waiting ? blocked : !draft && t("Nothing has changed")}
            onClick={store}
          >
            {conflict || (saving && !save.variables?.id) ? t("Make a copy") : t("Save")}
          </Button>
        }
      >
        {draft && (
          <div className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="text-sm text-fg2" role="status">
              {saving
                ? t("Saving the walkthrough")
                : !stored
                  ? t("This tab could not keep a draft. Save before leaving.")
                  : draft.recovered
                    ? t("Draft recovered in this tab")
                    : t("Draft kept in this tab")}
            </span>
            {waiting ? (
              <Button size="sm" onClick={() => refresh()}>
                {t("Refresh")}
              </Button>
            ) : (
              <Button size="sm" kind="ghost" disabled={saving} onClick={discard}>
                {t("Discard")}
              </Button>
            )}
          </div>
        )}
        {conflict && (
          <p role="alert" className="mb-3 text-sm">
            {t(
              "A newer version was saved while you were editing. Make a copy to keep your work, or discard this draft to open the newer version.",
            )}
          </p>
        )}
        {draft && save.error && (!conflict || save.error.code !== "conflict") && (
          <ErrorNote error={save.error} />
        )}
      </LookingAround>
      {preview && <Tour snapshot={preview} latest={p.version} close={() => setPreview(null)} />}
      {can("content.walkthrough_export") && <WebPage key={p.version} p={p} blocked={blocked} />}
    </>,
  );
}

function WebPage({ p, blocked }: { p: ContentProject; blocked: string | null }) {
  const page = useAction("content.walkthrough_export", { quiet: true });
  const made = !blocked && p.state === "approved" ? page.data : undefined;
  const output = useOp(
    "content.asset_get",
    { id: made?.asset.id ?? "" },
    { enabled: !!made, topics: TOPICS },
  );
  return (
    <Section
      title={t("Page for the web")}
      aside={
        <Button
          size="sm"
          busy={page.isPending}
          why={blocked ?? (p.state !== "approved" && t("Approve it first"))}
          onClick={() => page.mutate({ id: p.id, expected_version: p.version })}
        >
          {t("Make the page")}
        </Button>
      }
    >
      <p className="text-sm text-fg2">
        {t(
          "One page to look around the rooms, made only from photos cleared for the web. It is not put online from here.",
        )}
      </p>
      {made && output.data?.asset.state === "archived" && (
        <p className="mt-3 text-sm" role="status">
          {t("Restore the page in the library to download it again.")}
        </p>
      )}
      {made && output.error && <ErrorNote error={output.error} />}
      {made && !output.error && output.data?.asset.state === "active" && (
        <div className="mt-3 flex flex-col gap-1 text-sm" role="status">
          <p>{t("It is in the library as {name}.", { name: output.data.asset.name })}</p>
          <div>
            <Download id={made.asset.id} name={output.data.asset.name} />
          </div>
          {made.notes.map((n) => (
            <p key={n} className="text-fg2">
              {said(n)}
            </p>
          ))}
        </div>
      )}
      {!blocked && page.error && <ErrorNote error={page.error} />}
    </Section>
  );
}

/** A room photo, and whether furniture or views were added to it. */
function Photo({ id }: { id: string }) {
  const a = useOp("content.asset_get", { id }, { topics: TOPICS });
  const staged = a.data?.asset.provenance.virtually_staged;
  return (
    <div>
      <ThumbOf id={id} whole label={a.data?.asset.name} />
      {staged && <p className="mt-1 text-xs text-fg2">{t("Virtually staged")}</p>}
    </div>
  );
}
