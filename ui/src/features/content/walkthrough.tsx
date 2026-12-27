/**
 * A property walkthrough: rooms with their photos, which ones were virtually staged, and the page
 * made from it once it is approved and every photo may be used on the web. Looking around a room
 * and the spots that lead between rooms are in `hotspots.tsx`.
 */
import { useState, type RefObject } from "react";
import type { ContentProject } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Field, Input, Section } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Pick, ThumbOf, TOPICS } from "./common";
import { LookingAround, type Room as Looked } from "./hotspots";

type Room = { id: string; name: string; photos: string[]; note?: string | null };
type Body = { property: string; area?: string | null; price?: string | null; rooms: Room[] };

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

export default function WalkthroughBody({ p }: { p: ContentProject }) {
  const can = useCan();
  const body = p.body as Body;
  const [made, setMade] = useState<{ name: string; notes: string[] } | null>(null);
  const page = useAction("content.walkthrough_export", {
    quiet: true,
    onSuccess: (r) => setMade({ name: r.asset.name, notes: r.notes }),
  });
  return (
    <>
      <Section title={t("Rooms")}>
        <p className="mb-3 text-sm text-fg2">{[body.area, body.price].filter(Boolean).join(" · ")}</p>
        <ol className="flex flex-col gap-4">
          {body.rooms.map((r) => (
            <li key={r.id}>
              <h3 className="mb-2 text-sm font-medium">{r.name}</h3>
              <ul className="grid grid-cols-3 gap-2 sm:grid-cols-6" aria-label={r.name}>
                {r.photos.map((id) => (
                  <li key={id}>
                    <Photo id={id} />
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ol>
      </Section>
      <LookingAround p={p} rooms={body.rooms as Looked[]} />
      {can("content.walkthrough_export") && (
        <Section
          title={t("Page for the web")}
          aside={
            <Button
              size="sm"
              busy={page.isPending}
              why={p.state !== "approved" && t("Approve it first")}
              onClick={() => page.mutate({ id: p.id })}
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
          {made && (
            <div className="mt-3 flex flex-col gap-1 text-sm" role="status">
              <p>{t("It is in the library as {name}.", { name: made.name })}</p>
              {made.notes.map((n) => (
                <p key={n} className="text-fg2">
                  {said(n)}
                </p>
              ))}
            </div>
          )}
          {page.error && <ErrorNote error={page.error} />}
        </Section>
      )}
    </>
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
