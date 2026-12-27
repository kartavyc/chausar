import {
  ArrowRight,
  ArrowUpRight,
  BriefcaseBusiness,
  CalendarDays,
  ChartNoAxesCombined,
  Clock,
  FileSearch,
  FileText,
  Flag,
  FolderOpen,
  GalleryHorizontal,
  HandCoins,
  Image,
  ListChecks,
  Paperclip,
  PencilLine,
  Search,
  Sprout,
  Store,
  Target,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useId, useState } from "react";
import { t } from "@/i18n";
import { cx } from "@/kit";

export type Direction = "income" | "business" | "cv" | "pricing" | "design" | "file" | "brief";
export type FirstChoice = {
  direction: Direction;
  icon: LucideIcon;
  label: string;
  detail?: string;
  preview: string;
  pick: () => void;
};

// Describe the request being prepared. Nothing here queries a file, calls a model,
// or assumes we already know the person's work, customers or numbers.
function route(direction: Direction): [LucideIcon, string][] {
  switch (direction) {
    case "income":
      return [
        [Sprout, t("Skills")],
        [Store, t("Offer")],
        [Users, t("Buyers")],
      ];
    case "business":
      return [
        [Target, t("Target")],
        [CalendarDays, t("One week")],
        [ChartNoAxesCombined, t("Results")],
      ];
    case "cv":
      return [
        [FileText, t("CV")],
        [BriefcaseBusiness, t("Roles")],
        [Users, t("Clients")],
      ];
    case "pricing":
      return [
        [HandCoins, t("Price")],
        [Clock, t("Capacity")],
        [ChartNoAxesCombined, t("Estimate")],
      ];
    case "design":
      return [
        [Target, t("Audience")],
        [GalleryHorizontal, t("Designs")],
        [Image, t("Your pick")],
      ];
    case "file":
      return [
        [FolderOpen, t("Files")],
        [FileSearch, t("Preview")],
        [Paperclip, t("Attach or quote")],
      ];
    case "brief":
      return [
        [Users, t("Audience")],
        [Flag, t("Deadline")],
        [ListChecks, t("Checklist")],
      ];
  }
}

export function FirstChoices({ items }: { items: FirstChoice[] }) {
  const id = useId();
  const [shown, show] = useState<Direction>();
  const current = items.find((x) => x.direction === shown) ?? items[0];

  if (!current) return null;
  return (
    <div className="@container">
      <div className="grid min-w-0 overflow-hidden rounded-xl border border-line bg-surface @min-[32rem]:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
        <div className="flex min-w-0 flex-col gap-1 p-1.5">
          {items.map(({ direction, icon: Icon, label, detail, pick }) => {
            const active = direction === current.direction;
            return (
              <button
                type="button"
                key={direction}
                aria-describedby={id + direction}
                className={cx(
                  "group flex flex-1 items-center gap-3 rounded-lg p-2 text-left @min-[32rem]:p-2.5 focus-visible:-outline-offset-2",
                  active ? "bg-inner" : "hover:bg-inner",
                )}
                onFocus={() => show(direction)}
                onPointerEnter={(e) => {
                  if (e.pointerType === "mouse") show(direction);
                }}
                onClick={() => {
                  show(direction);
                  pick();
                }}
              >
                <span
                  aria-hidden
                  className={cx(
                    "grid size-8 shrink-0 place-items-center rounded-full",
                    direction === "business" || direction === "design" || direction === "brief"
                      ? "bg-mkt-tint text-mkt"
                      : direction === "file" || direction === "cv" || direction === "pricing"
                        ? "bg-sales-tint text-sales"
                        : "bg-accent-soft text-accent-text",
                  )}
                >
                  <Icon size={17} />
                </span>
                <span className="min-w-0 flex-1 wrap-anywhere">
                  <span className="block text-sm font-semibold">{label}</span>
                  {detail && <span className="mt-0.5 block text-xs text-fg2">{detail}</span>}
                </span>

                {direction === "cv" || direction === "file" ? (
                  <Paperclip size={15} aria-hidden className="shrink-0 text-mute" />
                ) : (
                  <ArrowUpRight
                    size={15}
                    aria-hidden
                    className="shrink-0 text-mute group-hover:text-accent-text"
                  />
                )}
              </button>
            );
          })}
        </div>
        <div
          aria-hidden
          className="flex min-w-0 flex-col justify-center gap-3 border-t border-line bg-linear-to-br from-accent-soft/70 to-inner p-3 @min-[32rem]:p-4 @min-[32rem]:border-t-0 @min-[32rem]:border-l"
        >
          <div className="flex items-start">
            {route(current.direction).map(([Icon, caption], index) => (
              <div
                key={caption}
                className="relative flex min-w-0 flex-1 flex-col items-center gap-1 text-center text-xs font-medium wrap-anywhere"
              >
                {index > 0 && (
                  <ArrowRight
                    size={15}
                    className="absolute top-2.5 left-0 -translate-x-1/2 text-accent-text"
                  />
                )}
                <span className="grid size-9 place-items-center rounded-full border border-line bg-surface text-accent-text">
                  <Icon size={18} />
                </span>
                {caption}
              </div>
            ))}
          </div>
          <div className="border-t border-line pt-3">
            <div className="mb-1 flex items-center gap-1.5 text-xs font-semibold text-fg2">
              {current.direction === "file" ? <Search size={13} /> : <PencilLine size={13} />}
              {current.direction === "file" ? t("Choose a file") : t("Draft request")}
            </div>
            {/* Stack the options to keep focus targets still as the preview changes. */}
            <div className="grid">
              {items.map((item) => (
                <p
                  key={item.direction}
                  id={id + item.direction}
                  className={cx(
                    "col-start-1 row-start-1 text-sm text-fg wrap-anywhere",
                    item !== current && "invisible",
                  )}
                >
                  {item.preview}
                </p>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
