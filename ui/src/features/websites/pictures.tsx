/**
 * The pictures on the site: the logo and each listing's photos, chosen from the content library.
 * The first photo of a listing is its main one. A build makes them ready for phones and checks that
 * each may be used on the web.
 */
import { useState } from "react";
import type { Listing, Photo, Room, SiteBody, SiteView } from "@/contracts";
import { useAction } from "@/engine";
import { Pick, ThumbOf } from "@/features/content/common";
import { t } from "@/i18n";
import { Button, Dialog, Section, Select } from "@/kit";
import { useCan } from "@/shell/role";
import { type Held, ROOMS, listingName, roomName } from "./types";

export function Pictures({ v }: { v: SiteView }) {
  const can = useCan();
  const save = useAction("sites.save", { quiet: true });
  const body = v.site.body;
  const may = can("sites.save");
  const held = new Map((v.held as Held[]).map((h) => [h.id, h.why]));
  const put = (b: SiteBody) => save.mutate({ site_id: v.site.id, title: v.site.title, body: b });
  const setListing = (i: number, l: Listing) =>
    put({ ...body, listings: (body.listings ?? []).map((x, j) => (j === i ? l : x)) });
  const logo = body.business?.logo ?? null;
  return (
    <>
      <Section title={t("Logo")}>
        <div className="flex items-center gap-3">
          {logo ? (
            <div className="w-24">
              <ThumbOf id={logo} label={t("Logo")} />
            </div>
          ) : (
            <p className="text-fg2">{t("No logo. The site shows the business name in its place.")}</p>
          )}
          {may && (
            <Choose
              title={t("Choose the logo")}
              one
              chosen={logo ? [logo] : []}
              onDone={(ids) => put({ ...body, business: { ...body.business, logo: ids[0] ?? null } })}
            >
              {logo ? t("Change the logo") : t("Choose a logo")}
            </Choose>
          )}
        </div>
      </Section>
      {(body.listings ?? []).length === 0 && (
        <p className="text-fg2">
          {t("No listings yet. Their photos are chosen here once the record has them.")}
        </p>
      )}
      {(body.listings ?? []).map((l, i) => (
        <Section
          key={l.id}
          title={listingName(l)}
          aside={
            held.has(l.id ?? "") &&
            (held.get(l.id ?? "") === "not_checked"
              ? t("Held back: its registration was not looked up yet")
              : t("Held back: no RERA number"))
          }
        >
          <ListingPhotos l={l} may={may} onChange={(x) => setListing(i, x)} />
        </Section>
      ))}
    </>
  );
}

function ListingPhotos({ l, may, onChange }: { l: Listing; may: boolean; onChange: (l: Listing) => void }) {
  const photos = l.photos ?? [];
  const set = (p: Photo[]) => onChange({ ...l, photos: p });
  return (
    <>
      {photos.length === 0 ? (
        <p className="mb-2 text-fg2">{t("No photos. The listing shows its facts without a picture.")}</p>
      ) : (
        <ul className="mb-3 grid grid-cols-3 gap-3 narrow:grid-cols-2">
          {photos.map((p, i) => (
            <li key={`${p.asset_id}-${i}`} className="min-w-0">
              <ThumbOf id={p.asset_id ?? ""} label={`${roomName(p.room)}, ${listingName(l)}`} />
              {i === 0 && <p className="mt-1 text-xs text-mute">{t("Main photo")}</p>}
              {may ? (
                <div className="mt-1 flex flex-col gap-1">
                  <Select<Room>
                    label={t("What photo {n} shows", { n: i + 1 })}
                    value={p.room ?? "other"}
                    onChange={(room) => set(photos.map((x, j) => (j === i ? { ...x, room } : x)))}
                    options={ROOMS.map((r) => ({ value: r, label: roomName(r) }))}
                  />
                  <div className="flex flex-wrap gap-1">
                    {i > 0 && (
                      <Button
                        size="sm"
                        kind="ghost"
                        onClick={() => set([photos[i]!, ...photos.filter((_, j) => j !== i)])}
                      >
                        {t("Make it the main photo")}
                      </Button>
                    )}
                    <Button size="sm" kind="ghost" onClick={() => set(photos.filter((_, j) => j !== i))}>
                      {t("Take it off")}
                    </Button>
                  </div>
                </div>
              ) : (
                <p className="mt-1 text-sm text-fg2">{roomName(p.room)}</p>
              )}
            </li>
          ))}
        </ul>
      )}
      {may && (
        <Choose
          title={t("Photos of {listing}", { listing: listingName(l) })}
          chosen={photos.map((p) => p.asset_id ?? "")}
          onDone={(ids) =>
            set(ids.map((id) => photos.find((p) => p.asset_id === id) ?? { asset_id: id, room: "other" }))
          }
        >
          {t("Choose photos")}
        </Choose>
      )}
    </>
  );
}

/** Pick from the library in a window; nothing changes until Done. */
function Choose({
  title,
  chosen,
  one,
  onDone,
  children,
}: {
  title: string;
  chosen: string[];
  one?: boolean;
  onDone: (ids: string[]) => void;
  children: string;
}) {
  const [open, setOpen] = useState(false);
  const [ids, setIds] = useState(chosen);
  return (
    <>
      <Button
        size="sm"
        onClick={() => {
          setIds(chosen);
          setOpen(true);
        }}
      >
        {children}
      </Button>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={title}
        about={t("Only pictures the client owns or may use on the web pass the checks.")}
        width="lg"
        actions={
          <>
            <Button onClick={() => setOpen(false)}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              onClick={() => {
                onDone(ids);
                setOpen(false);
              }}
            >
              {t("Done")}
            </Button>
          </>
        }
      >
        <Pick chosen={ids} onChange={setIds} one={one} label={t("Pictures in the library")} />
      </Dialog>
    </>
  );
}
