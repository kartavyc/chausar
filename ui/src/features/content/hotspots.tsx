/**
 * Looking around a walkthrough: a 360-degree photo per room, and spots on it that take the visitor
 * to another room. A spot is placed by clicking the photo, dragged, or moved with the arrow keys
 * (Shift for bigger steps), and the view beside it shows roughly what the visitor sees there. The
 * page made for the web bends the photo into a real view; this one only crops it.
 */
import { type KeyboardEvent, type PointerEvent, type ReactNode, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Section, Select } from "@/kit";
import { useCan } from "@/shell/role";
import { Pick, ThumbOf } from "./common";

export type Spot = { to: string; yaw: number; pitch: number; label?: string | null };
export type Room = {
  id: string;
  name: string;
  photos: string[];
  panorama?: string | null;
  note?: string | null;
  hotspots?: Spot[];
};

const clampPitch = (p: number) => Math.max(-90, Math.min(90, Math.round(p)));
const wrapYaw = (y: number) => {
  const r = Math.round(y);
  return ((((r + 180) % 360) + 360) % 360) - 180;
};
/** Where a direction sits on the flat photo, in percent. */
const at = (s: { yaw: number; pitch: number }) => ({
  x: ((s.yaw + 180) / 360) * 100,
  y: ((90 - s.pitch) / 180) * 100,
});

export function LookingAround({
  rooms,
  onChange,
  action,
  children,
  locked,
}: {
  rooms: Room[];
  onChange: (rooms: Room[]) => void;
  action: ReactNode;
  children: ReactNode;
  locked: boolean;
}) {
  const can = useCan();
  const may = can("content.project_save");
  // Keep the project snapshot the picker was opened on. A refresh while it
  // is open must not attach the chosen photo to somebody else's edit.
  const [adding, setAdding] = useState<{ room: Room; choose: (id: string) => void } | null>(null);
  const set = (id: string, r: Partial<Room>) => {
    if (may && !locked) onChange(rooms.map((x) => (x.id === id ? { ...x, ...r } : x)));
  };
  return (
    <Section
      title={t("Looking around")}
      aside={may && action}
      className="[&>header]:sticky [&>header]:top-0 [&>header]:z-10 [&>header]:bg-bg [&>header]:py-1.5"
    >
      {children}
      <p className="mb-4 text-sm text-fg2">
        {t("A 360-degree photo of a room lets the visitor look around it. Spots on it lead to other rooms.")}
      </p>
      <fieldset className="min-w-0" disabled={locked}>
        <ol className="flex flex-col gap-8">
          {rooms.map((r) => (
            <li key={r.id}>
              <h3 className="mb-2 text-sm font-medium">{r.name}</h3>
              {r.panorama ? (
                <Editor room={r} rooms={rooms} may={may} onChange={(x) => set(r.id, x)} />
              ) : (
                <p className="text-sm text-mute">{t("No 360-degree photo yet.")}</p>
              )}
              {may && (
                <Button
                  size="sm"
                  className="mt-2"
                  onClick={() => setAdding({ room: r, choose: (panorama) => set(r.id, { panorama }) })}
                >
                  {r.panorama ? t("Choose another 360-degree photo") : t("Add a 360-degree photo")}
                </Button>
              )}
            </li>
          ))}
        </ol>
      </fieldset>
      {adding && may && (
        <Choose
          room={adding.room}
          onClose={() => setAdding(null)}
          onPick={(id) => {
            adding.choose(id);
            setAdding(null);
          }}
        />
      )}
    </Section>
  );
}

function Choose({
  room,
  onClose,
  onPick,
}: {
  room: Room;
  onClose: () => void;
  onPick: (id: string) => void;
}) {
  const [chosen, setChosen] = useState<string[]>(room.panorama ? [room.panorama] : []);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("360-degree photo of {room}", { room: room.name })}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            why={!chosen.length && t("Choose a photo first")}
            onClick={() => chosen[0] && onPick(chosen[0])}
          >
            {t("Use it")}
          </Button>
        </>
      }
    >
      <p className="mb-3 text-sm text-fg2">
        {t(
          "A 360-degree photo is twice as wide as it is tall, as a 360 camera or a phone's panorama mode makes it.",
        )}
      </p>
      <Pick one label={t("Photo")} chosen={chosen} onChange={setChosen} />
    </Dialog>
  );
}

function Editor({
  room,
  rooms,
  may,
  onChange,
}: {
  room: Room;
  rooms: Room[];
  may: boolean;
  onChange: (r: Partial<Room>) => void;
}) {
  const spots = room.hotspots ?? [];
  const others = rooms.filter((r) => r.id !== room.id);
  const [selected, setChosen] = useState<number | null>(spots.length ? 0 : null);
  const chosen = selected !== null && spots[selected] ? selected : spots.length ? 0 : null;
  const [target, setTo] = useState(others[0]?.id ?? "");
  const to = others.some((r) => r.id === target) ? target : (others[0]?.id ?? "");
  const box = useRef<HTMLDivElement>(null);
  const dragging = useRef<number | null>(null);
  const name = (id: string) => rooms.find((r) => r.id === id)?.name ?? id;
  const put = (n: number, s: Partial<Spot>) =>
    onChange({ hotspots: spots.map((x, i) => (i === n ? { ...x, ...s } : x)) });
  const direction = (e: { clientX: number; clientY: number }) => {
    const b = box.current?.getBoundingClientRect();
    if (!b) return null;
    const x = (e.clientX - b.left) / b.width;
    const y = (e.clientY - b.top) / b.height;
    return { yaw: wrapYaw(x * 360 - 180), pitch: clampPitch(90 - y * 180) };
  };
  const keys = (n: number) => (e: KeyboardEvent) => {
    const step = e.shiftKey ? 10 : 1;
    const s = spots[n];
    if (!s) return;
    const move: Record<string, Partial<Spot>> = {
      ArrowLeft: { yaw: wrapYaw(s.yaw - step) },
      ArrowRight: { yaw: wrapYaw(s.yaw + step) },
      ArrowUp: { pitch: clampPitch(s.pitch + step) },
      ArrowDown: { pitch: clampPitch(s.pitch - step) },
    };
    const m = move[e.key];
    if (m) {
      e.preventDefault();
      put(n, m);
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      onChange({ hotspots: spots.filter((_, i) => i !== n) });
      setChosen(null);
    }
  };
  const spot = spots[chosen ?? -1];
  return (
    <div className="flex flex-col gap-4 lg:flex-row">
      <div className="min-w-0 flex-1">
        <div
          ref={box}
          className="relative select-none"
          onPointerMove={(e: PointerEvent) => {
            if (dragging.current === null) return;
            const d = direction(e);
            if (d) put(dragging.current, d);
          }}
          onPointerUp={() => (dragging.current = null)}
          onPointerCancel={() => (dragging.current = null)}
          onLostPointerCapture={() => (dragging.current = null)}
        >
          {/* A click on the photo moves the chosen spot there; the keys do it from the spot itself. */}
          <button
            type="button"
            tabIndex={-1}
            aria-hidden
            className="block w-full cursor-crosshair"
            onClick={(e) => {
              if (!may || chosen === null) return;
              const d = direction(e);
              if (d) put(chosen, d);
            }}
          >
            <ThumbOf id={room.panorama!} whole label={t("360-degree photo of {room}", { room: room.name })} />
          </button>

          {spots.map((s, n) => {
            const p = at(s);
            return (
              <button
                key={n}
                type="button"
                aria-label={t("Spot to {room}, {yaw} degrees across, {pitch} up", {
                  room: name(s.to),
                  yaw: s.yaw,
                  pitch: s.pitch,
                })}
                aria-pressed={chosen === n}
                onFocus={() => setChosen(n)}
                onKeyDown={may ? keys(n) : undefined}
                onPointerDown={(e) => {
                  if (!may) return;
                  setChosen(n);
                  dragging.current = n;
                  e.currentTarget.setPointerCapture(e.pointerId);
                }}
                className={`absolute size-5 touch-none -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-on-selected shadow ${
                  chosen === n ? "bg-selected outline-2 outline-offset-2 outline-focus" : "bg-selected/70"
                }`}
                style={{ left: `${p.x}%`, top: `${p.y}%` }}
              />
            );
          })}
        </div>
        {may && (
          <div className="mt-3 flex flex-wrap items-end gap-2">
            {others.length ? (
              <>
                <Field label={t("Leads to")}>
                  <Select
                    value={to}
                    onChange={setTo}
                    options={others.map((r) => ({ value: r.id, label: r.name }))}
                  />
                </Field>
                <Button
                  size="sm"
                  onClick={() => {
                    onChange({ hotspots: [...spots, { to, yaw: 0, pitch: 0, label: null }] });
                    setChosen(spots.length);
                  }}
                >
                  {t("Add a spot")}
                </Button>
              </>
            ) : (
              <p className="text-sm text-mute">{t("Add another room to have somewhere to lead.")}</p>
            )}
          </div>
        )}
        {may && spots.length > 0 && (
          <p className="mt-2 text-xs text-mute">
            {t(
              "Click the photo to move the chosen spot, or drag it. With a spot chosen, the arrow keys move it, with Shift in bigger steps, and Delete takes it out.",
            )}
          </p>
        )}
      </div>
      {spot && (
        <div className="w-full shrink-0 lg:w-80">
          <h4 className="mb-2 text-sm font-medium">{t("As the visitor sees it")}</h4>
          <Visitor
            panorama={room.panorama!}
            spot={spot}
            label={spot.label || t("Go to {room}", { room: name(spot.to) })}
          />
          <p className="mt-1 text-xs text-mute">
            {t("Close to the page's view; the page bends the photo, this only crops it.")}
          </p>
          {may && (
            <Field label={t("Words on the spot")} className="mt-3">
              <Input
                value={spot.label ?? ""}
                placeholder={t("Go to {room}", { room: name(spot.to) })}
                onChange={(e) => put(chosen!, { label: e.target.value || null })}
              />
            </Field>
          )}
        </div>
      )}
    </div>
  );
}

/** A 90-degree window of the flat photo around the spot, with the spot's button where it falls. */
function Visitor({ panorama, spot, label }: { panorama: string; spot: Spot; label: string }) {
  const p = at(spot);
  // The window is a quarter of the photo across; it is 16 by 9.
  const scale = 4;
  return (
    <div
      className="relative aspect-video w-full overflow-hidden rounded-lg border border-line bg-inner"
      aria-hidden
    >
      <div
        className="absolute"
        style={{
          width: `${scale * 100}%`,
          left: `${50 - (p.x / 100) * scale * 100}%`,
          top: `50%`,
          transform: `translateY(-${p.y}%)`,
        }}
      >
        <ThumbOf id={panorama} whole label="" />
      </div>
      <span className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 max-w-[90%] rounded-full bg-selected px-3 py-1.5 text-center text-xs text-on-selected shadow wrap-anywhere">
        {label}
      </span>
    </div>
  );
}
