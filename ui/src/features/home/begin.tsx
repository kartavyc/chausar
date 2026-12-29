/**
 * Ways to begin, shown until there is a conversation. Most go into the box above as words to finish or
 * change; nothing is sent until the person sends it. The box also listens: its microphone is the way to
 * begin by speaking.
 */
import {
  ArrowUpRight,
  BriefcaseBusiness,
  ContactRound,
  FileUser,
  PencilLine,
  Paperclip,
  type LucideIcon,
  PackageOpen,
  Plug,
  Sheet,
  Signpost,
  Sprout,
  Store,
  UserPlus,
} from "lucide-react";
import { type RefObject, useId, useState } from "react";
import { type OpName, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, cx } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Example } from "@/features/start/example";
import { useOfferDraft } from "@/features/chat/draft-offer";
import type { HomeBox } from "./ask";

type Way = { file?: boolean; icon: LucideIcon; title: string; about?: string; needs?: OpName } & (
  { words: string } | { to: string }
);
const featured: (Way & { words: string })[] = [
  {
    icon: Sprout,
    about: "Turn a skill or interest into a service you can sell.",
    title: "Find out how I could earn more",
    words:
      "Ask about my skills and time, one question at a time. Suggest a service I could sell, who would buy it and how to reach my first customer.",
  },
  {
    icon: Store,
    about: "Find a bottleneck and plan a first week of changes.",
    title: "Describe my business",
    words:
      "Help me grow the business I already run. Ask one question at a time, then suggest a seven-day test with a target and daily actions. My business is ",
  },
  {
    icon: FileUser,
    about: "Explore ways to earn with your experience.",
    title: "Start from my CV",
    words:
      "Here is my CV. Summarise my strengths and ask what kind of work I want. Wait for my answer before searching or contacting anyone.",
    file: true,
  },
];
const more: Way[] = [
  {
    icon: BriefcaseBusiness,
    title: "Describe the work I do",
    words: "The work I do is ",
  },
  {
    icon: ContactRound,
    title: "Start from my LinkedIn export",
    words:
      "Here is my LinkedIn export. Summarise my strengths and ask what kind of work I want. Wait for my answer before searching or contacting anyone.",
    file: true,
  },
  {
    icon: Sheet,
    title: "Bring in my customers from a sheet",
    words: "This sheet has my customers. Bring them in, tell me what is missing, and who to follow up first.",
    file: true,
  },
  {
    icon: PackageOpen,
    title: "Bring in work that runs already",
    words:
      "These files show how my work runs today. Tell me what you understand, what is missing, and what you could take over first. Change nothing yet.",
    file: true,
  },
  { icon: Signpost, title: "Look through playbooks", to: "/playbooks", needs: "playbooks.preview" },
  { icon: UserPlus, title: "Make an agent of my own", to: "/agents?new=1", needs: "agents.create" },
  { icon: Plug, title: "Connect my tools", to: "/connections", needs: "connectors.list" },
];

export function Begin({ box }: { box: RefObject<HomeBox | null> }) {
  const id = useId();
  const [preview, setPreview] = useState(featured[0]);
  const setDraft = useOfferDraft("home");
  const [all, setAll] = useState(false);
  const here: Partial<Record<OpName, boolean>> = {
    "playbooks.preview": useHas("playbooks.preview"),
    "agents.create": useHas("agents.create"),
    "connectors.list": useHas("connectors.list"),
  };
  const can = useCan();
  const begin = (w: Way) => {
    if ("to" in w) return go(w.to);
    if (!setDraft(t(w.words), { file: w.file })) return;
    box.current?.focus();
    if (w.file) box.current?.pick();
  };
  const open = more.filter((w) => !w.needs || (here[w.needs] && can(w.needs)));
  return (
    <>
      <div className="mt-7">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-base font-semibold">{t("Ways to start")}</h3>
          <Example />
        </div>
        <div className="grid items-stretch gap-3 @min-[36rem]:grid-cols-2 @min-[36rem]:gap-6">
          <div className="-mx-2 space-y-1">
            {featured.map((w, index) => (
              <button
                key={w.title}
                type="button"
                className={cx(
                  "group flex w-full items-center gap-3 rounded-lg p-2.5 text-left",
                  preview === w ? "bg-inner" : "hover:bg-hover",
                )}
                aria-describedby={id + index}
                onPointerEnter={(e) => {
                  if (e.pointerType === "mouse") setPreview(w);
                }}
                onFocus={() => setPreview(w)}
                onClick={() => {
                  setPreview(w);
                  begin(w);
                }}
              >
                <w.icon
                  size={18}
                  aria-hidden
                  className={cx("shrink-0", preview === w ? "text-accent-text" : "text-fg2")}
                />
                <span className="min-w-0 flex-1 wrap-anywhere">
                  <span className="block font-medium">{t(w.title)}</span>
                  {w.about && <span className="mt-0.5 block text-sm text-fg2">{t(w.about)}</span>}
                </span>
                {w.file ? (
                  <Paperclip size={15} aria-hidden className="shrink-0 text-mute" />
                ) : (
                  <ArrowUpRight
                    size={15}
                    aria-hidden
                    className="shrink-0 text-mute group-hover:text-accent-text"
                  />
                )}
              </button>
            ))}
          </div>
          <div className="flex flex-col justify-center rounded-xl bg-inner px-5 py-4">
            <div className="mb-2 flex items-center gap-2 text-sm font-medium text-fg2">
              <PencilLine size={15} aria-hidden />
              {t("Draft request")}
            </div>
            {/* Keep the layout still as keyboard and pointer move through the examples. */}
            <div className="grid">
              {featured.map((w, index) => (
                <p
                  key={w.title}
                  id={id + index}
                  className={cx(
                    "col-start-1 row-start-1 leading-relaxed wrap-anywhere",
                    preview !== w && "invisible",
                  )}
                >
                  {t(w.words)}
                </p>
              ))}
            </div>
          </div>
        </div>
        {all && (
          <div className="mt-4 divide-y divide-line border-y border-line">
            {open.map((w) => (
              <button
                type="button"
                key={w.title}
                className="group flex w-full items-center gap-3 px-2.5 py-3 text-left hover:bg-inner focus-visible:-outline-offset-2"
                onClick={() => begin(w)}
              >
                <w.icon size={18} aria-hidden className="shrink-0 text-fg2" />
                <span className="min-w-0 flex-1">
                  <span className="block font-medium">{t(w.title)}</span>
                  {w.about && <span className="mt-0.5 block text-sm text-mute">{t(w.about)}</span>}
                </span>
                {w.file ? (
                  <Paperclip size={15} aria-hidden className="text-mute" />
                ) : (
                  <ArrowUpRight size={15} aria-hidden className="text-mute group-hover:text-accent-text" />
                )}
              </button>
            ))}
          </div>
        )}
      </div>
      {open.length > 0 && (
        <Button kind="ghost" size="sm" className="mt-2" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? t("Show less") : t("Other ways to begin")}
        </Button>
      )}
    </>
  );
}
