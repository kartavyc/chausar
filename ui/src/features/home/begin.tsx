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
import { type RefObject, useState } from "react";
import { type OpName, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { FirstChoices, type Direction } from "@/features/chat/first-choice";
import { Example } from "@/features/start/example";
import { DraftOffer, useOfferDraft } from "@/features/chat/draft-offer";
import { type ComposerHandle } from "@/features/chat/composer";

type Way = { file?: boolean; icon: LucideIcon; title: string; about?: string; needs?: OpName } & (
  { words: string } | { to: string }
);
const featured: (Way & { direction: Direction; words: string })[] = [
  {
    icon: Sprout,
    direction: "income",
    about: "Turn a skill or interest into a service you can sell.",
    title: "Find out how I could earn more",
    words:
      "Ask about my skills and time, one question at a time. Suggest a service I could sell, who would buy it and how to reach my first customer.",
  },
  {
    icon: Store,
    direction: "business",
    about: "Find a bottleneck and plan a first week of changes.",
    title: "Describe my business",
    words:
      "Help me grow the business I already run. Ask one question at a time, then suggest a seven-day test with a target and daily actions. My business is ",
  },
  {
    icon: FileUser,
    direction: "cv",
    about: "Find roles and clients that fit your experience.",
    title: "Start from my CV",
    words: "Here is my CV. Tell me what you take from it, then help me find work that would pay me better.",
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
      "Here is the file LinkedIn gave me about myself. Tell me what you take from it, then help me find work that would pay me better.",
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

/** True only once we know there has been no conversation yet. */
export function useNothingYet(): boolean {
  const { data } = useOp("conversations.list", { limit: 1 });
  return data?.length === 0;
}

export function Begin({ box }: { box: RefObject<ComposerHandle | null> }) {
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
      <DraftOffer
        area="home"
        after={(file) => {
          box.current?.focus();
          if (file) box.current?.pick();
        }}
      />
      <div className="mt-7">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-base font-semibold">{t("Ways to start")}</h3>
          <Example />
        </div>
        <FirstChoices
          items={featured.map((w) => ({
            direction: w.direction,
            label: t(w.title),
            detail: w.about && t(w.about),
            preview: t(w.words),
            icon: w.icon,
            pick: () => begin(w),
          }))}
        />
        {all && (
          <div className="mt-2 divide-y divide-line overflow-hidden rounded-xl border border-line bg-surface">
            {open.map((w) => (
              <button
                type="button"
                key={w.title}
                className="group flex w-full items-center gap-3.5 px-4 py-3 text-left hover:bg-inner focus-visible:-outline-offset-2"
                onClick={() => begin(w)}
              >
                <span
                  className={`grid size-9 shrink-0 place-items-center rounded-full ${w.icon === Store ? "bg-mkt-tint text-mkt" : w.file ? "bg-sales-tint text-sales" : "bg-accent-soft text-accent-text"}`}
                >
                  <w.icon size={18} aria-hidden />
                </span>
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
