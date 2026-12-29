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
import { type RefObject, useId, useState } from "react";
import { type OpName, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Example } from "@/features/start/example";
import { useOfferDraft } from "@/features/chat/draft-offer";
import type { HomeBox } from "./ask";

type Way = { file?: boolean; icon: LucideIcon; title: string; needs?: OpName } & (
  { words: string } | { to: string }
);
const featured: (Way & { words: string })[] = [
  {
    icon: Sprout,
    title: "Find out how I could earn more",
    words:
      "Ask about my skills and time, one question at a time. Suggest a service I could sell, who would buy it and how to reach my first customer.",
  },
  {
    icon: Store,
    title: "Describe my business",
    words:
      "Help me grow the business I already run. Ask one question at a time, then suggest a seven-day test with a target and daily actions. My business is ",
  },
  {
    icon: FileUser,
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
  const [preview, setPreview] = useState<Way>();
  const me = useOp("people.me", {});
  const files = me.isSuccess && me.data.agents == null;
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
  const ways = featured.filter((w) => !w.file || files);
  const open = more.filter((w) => (!w.file || files) && (!w.needs || (here[w.needs] && can(w.needs))));
  return (
    <section className="mt-4" aria-label={t("Ways to start")}>
      <div className="flex flex-wrap gap-2">
        {ways.map((w, index) => (
          <button
            key={w.title}
            type="button"
            className="inline-flex min-h-9 max-w-full items-center gap-2 rounded-full border border-line-strong px-3 py-1.5 text-left text-sm font-medium text-fg2 hover:bg-inner hover:text-fg focus-visible:text-fg touch:min-h-10"
            aria-describedby={id + index}
            onPointerEnter={(e) => {
              if (e.pointerType === "mouse") setPreview(w);
            }}
            onPointerLeave={() => setPreview(undefined)}
            onFocus={() => setPreview(w)}
            onBlur={() => setPreview(undefined)}
            onClick={() => begin(w)}
          >
            <w.icon size={15} aria-hidden className="shrink-0" />
            {t(w.title)}
          </button>
        ))}
      </div>
      <div className="mt-2 flex flex-wrap items-center gap-x-1 gap-y-1">
        <h3 className="sr-only">{t("Ways to start")}</h3>
        <Button kind="ghost" size="sm" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? t("Show less") : t("Other ways to begin")}
        </Button>
        <Example />
      </div>
      {ways.map((w, index) => (
        <p
          key={w.title}
          id={id + index}
          hidden={preview !== w}
          className="mt-2 px-2.5 text-sm leading-relaxed text-fg2"
        >
          {t(w.words)}
        </p>
      ))}
      {all && (
        <div className="mt-3 divide-y divide-line border-y border-line">
          {open.map((w) => (
            <button
              type="button"
              key={w.title}
              className="group flex w-full items-center gap-3 px-2.5 py-2.5 text-left hover:bg-inner focus-visible:-outline-offset-2"
              onClick={() => begin(w)}
            >
              <w.icon size={16} aria-hidden className="shrink-0 text-fg2" />
              <span className="min-w-0 flex-1 font-medium">{t(w.title)}</span>
              {w.file ? (
                <Paperclip size={15} aria-hidden className="text-mute" />
              ) : (
                <ArrowUpRight size={15} aria-hidden className="text-mute group-hover:text-accent-text" />
              )}
            </button>
          ))}
        </div>
      )}
    </section>
  );
}
