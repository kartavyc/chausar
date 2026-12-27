import { Laptop, Server as ServerIcon } from "lucide-react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import type { Server } from "@/engine/servers";
import { t } from "@/i18n";
import { cx } from "@/kit/cx";
import { isMac } from "@/kit/format";
import { Keys } from "@/kit/keys";
import { Tip } from "@/kit/overlay";
import { useNarrow } from "@/shell/layout";
import { usePlace } from "@/shell/router";
import {
  type ComputerBinding,
  local,
  locationName,
  moveComputer,
  switchComputer,
  useComputerBindings,
  useComputerKeys,
} from "./computer-keys";
import { useComputerUnread } from "./computer-unread";

export function ComputerFrame({ server, children }: { server: Server | null; children: ReactNode }) {
  const bindings = useComputerBindings();
  const narrow = useNarrow();
  const { query } = usePlace();
  const enabled = !!server && bindings.length > 1 && query.get("compact") !== "1";
  const show = enabled && !narrow;
  useComputerKeys(server, bindings, enabled);
  return (
    <div className={show ? "flex h-dvh min-h-0" : "contents"}>
      {show && server && <ComputerRail here={server} bindings={bindings} />}
      <div className={show ? "min-w-0 flex-1" : "contents"}>{children}</div>
    </div>
  );
}

function ComputerRail({ here, bindings }: { here: Server; bindings: ComputerBinding[] }) {
  const [drag, setDrag] = useState<string>();
  const [over, setOver] = useState<string>();
  const [announcement, announce] = useState("");
  const focus = useRef<HTMLButtonElement>(null);
  const linked = bindings.filter(({ server }) => !local(server));
  const movable = linked.length > 1;
  useLayoutEffect(() => {
    focus.current?.focus();
    focus.current = null;
  }, [bindings]);

  const clearDrag = () => {
    setDrag(undefined);
    setOver(undefined);
  };
  const move = (server: Server, to: number, button?: HTMLButtonElement) => {
    const target = linked[to];
    if (!target || !moveComputer(server.id, target.server.id)) return;
    focus.current = button ?? null;
    announce(
      t("{name} moved to position {position}", {
        name: locationName(server),
        position: bindings.indexOf(target) + 1,
      }),
    );
  };

  return (
    <nav
      aria-label={t("Computers")}
      className="w-14 shrink-0 overflow-y-auto border-r border-line bg-inner pt-2"
    >
      <ul className="flex flex-col gap-1 px-1.5">
        {bindings.map((binding) => {
          const { server } = binding;
          const canMove = movable && !local(server);
          const position = linked.indexOf(binding);
          return (
            <li
              key={server.id}
              draggable={canMove}
              className={cx(
                "rounded-md",
                canMove && "cursor-grab active:cursor-grabbing",
                drag === server.id && "opacity-60",
                over === server.id && drag !== over && "bg-hover ring-1 ring-inset ring-fg2",
              )}
              onDragStart={(event) => {
                if (!canMove) return;
                event.dataTransfer.setData("text/plain", "");
                event.dataTransfer.effectAllowed = "move";
                setDrag(server.id);
              }}
              onDragOver={(event) => {
                if (!canMove || !drag) return;
                event.preventDefault();
                event.dataTransfer.dropEffect = "move";
                setOver(server.id);
              }}
              onDrop={(event) => {
                const source = linked.find((item) => item.server.id === drag)?.server;
                if (!canMove || !source) return;
                event.preventDefault();
                move(source, position);
                clearDrag();
              }}
              onDragEnd={clearDrag}
            >
              <ComputerButton
                {...binding}
                active={here.id === server.id}
                select={() => switchComputer(here, server)}
                move={canMove ? (by, button) => move(server, position + by, button) : undefined}
              />
            </li>
          );
        })}
      </ul>
      <span role="status" className="sr-only">
        {announcement}
      </span>
    </nav>
  );
}

function ComputerButton({
  server,
  combo,
  active,
  select,
  move,
}: ComputerBinding & {
  active: boolean;
  select: () => void;
  move?: (by: -1 | 1, button: HTMLButtonElement) => void;
}) {
  const unread = useComputerUnread(server);
  const name = locationName(server);
  const Icon = local(server) ? Laptop : ServerIcon;
  const number = combo?.at(-1);
  const switchKeys = number ? `Control+${isMac ? "Meta" : "Shift"}+${number}` : "";
  const moveKeys = move ? "Alt+ArrowUp Alt+ArrowDown" : "";
  return (
    <Tip
      side="right"
      text={
        <>
          <span className="flex items-center gap-2">
            <bdi>{name}</bdi>
            {combo && <Keys combo={combo} />}
          </span>
          {active && <span className="block">{t("Current computer")}</span>}
          {unread && <span className="block">{t("Unread messages")}</span>}
          {move && (
            <span className="flex items-center gap-2">
              {t("Move computer")} <Keys combo="alt+up" /> <Keys combo="alt+down" />
            </span>
          )}
        </>
      }
    >
      <button
        type="button"
        aria-label={unread ? t("{name}, unread messages", { name }) : name}
        aria-pressed={active}
        aria-keyshortcuts={[switchKeys, moveKeys].filter(Boolean).join(" ") || undefined}
        className={cx(
          "relative grid h-11 w-full place-items-center rounded-md outline-offset-[-2px] focus-visible:outline-2 focus-visible:outline-fg2",
          active ? "bg-surface text-fg ring-1 ring-inset ring-line-strong" : "text-fg2 hover:bg-hover",
        )}
        onClick={select}
        onKeyDown={(event) => {
          if (!move || !event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
          if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
          event.preventDefault();
          move(event.key === "ArrowUp" ? -1 : 1, event.currentTarget);
        }}
      >
        {active && <span className="absolute left-0 h-5 w-0.5 rounded-r-full bg-fg" aria-hidden />}
        <Icon size={19} strokeWidth={1.75} aria-hidden />
        {number && (
          <span className="absolute right-1 bottom-0.5 text-[0.625rem]" aria-hidden>
            {number}
          </span>
        )}
        {unread && <span className="absolute top-1 right-1 size-2 rounded-full bg-accent-text" aria-hidden />}
      </button>
    </Tip>
  );
}
