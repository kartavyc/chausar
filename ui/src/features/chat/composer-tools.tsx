import {
  AtSign,
  BookOpen,
  ChevronDown,
  FolderOpen,
  Globe,
  GraduationCap,
  MousePointer2,
  Plug,
  SlidersHorizontal,
  Wrench,
} from "lucide-react";
import { lazy, type RefObject, Suspense, useState } from "react";
import type { LessonTeacher } from "@/features/browser/lesson-dialog";
import { useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Menu, type MenuItem } from "@/kit";
import { ComposerMoreMenu, type ComposerMore } from "./composer-more";
import { canPickElement, ElementPicker } from "./element-picker";
import { useMeetingNotes } from "./meetings";
import type { useSuggest } from "./suggest";

const TeachTask = lazy(() => import("./teach-task").then((m) => ({ default: m.TeachTask })));

/** Keep dialogs outside the menu so closing it never discards a recording or a selection.
 * File and app shortcuts use the same permissions and pickers as the menu. */
export function ComposerTools({
  more,
  suggest,
  group,
  sending,
  voiceActive,
  addNotes,
  element,
  teach,
}: {
  more?: ComposerMore;
  suggest: ReturnType<typeof useSuggest>;
  group: boolean;
  sending: boolean;
  voiceActive: boolean;
  addNotes: (words: string) => void;
  element?: { disabled: boolean; attach: (lines: string[]) => void; returnTo: RefObject<HTMLElement | null> };
  /** Set where the owner may teach from this chat. */
  teach?: {
    adapt: (prompt: string) => void;
    returnTo: RefObject<HTMLElement | null>;
    teacher?: LessonTeacher;
  };
}) {
  const meeting = useMeetingNotes(addNotes);
  const [picking, pick] = useState(false);
  // Held apart from `teach`, so typed words survive an engine restart.
  const [teaching, setTeaching] = useState<NonNullable<typeof teach>>();
  const proposes = useHas("skills.propose_lesson");
  const saves = useHas("workflows.save");
  const items: MenuItem[] = [
    suggest.browse && { label: t("Browse workspace"), icon: FolderOpen, onSelect: suggest.browse },
    element &&
      canPickElement() && {
        label: t("Pick a Mac element"),
        icon: MousePointer2,
        disabled: element.disabled,
        onSelect: () => pick(true),
      },
    "separator",
    suggest.skills.length > 0 && { label: t("Use a skill"), icon: BookOpen, items: suggest.skills },
    suggest.browseTools && {
      label: t("Choose a connected tool"),
      icon: Wrench,
      onSelect: suggest.browseTools,
    },
    (group || suggest.agents.available.length > 0 || suggest.references.supported) && {
      icon: AtSign,
      label: suggest.references.supported ? t("Add a mention") : t("Bring someone in"),
      disabled: sending,
      onSelect: () => suggest.open("@"),
    },
    suggest.canChooseTab && {
      icon: Globe,
      label: t("Mention a browser tab"),
      disabled: sending,
      onSelect: () => suggest.open("@tab:"),
    },
    "separator",
    suggest.connect && { label: t("Connect an app"), icon: Plug, onSelect: suggest.connect },
    meeting && { ...meeting.item, disabled: sending || voiceActive },
    !!teach &&
      (proposes || saves) && {
        icon: GraduationCap,
        label: t("Teach a task"),
        disabled: sending,
        onSelect: () => setTeaching(teach),
      },
  ];
  if (
    !more &&
    !picking &&
    !meeting?.dialog &&
    !items.some((item) => item && item !== "separator") &&
    !teaching
  )
    return null;
  return (
    <>
      {more ? (
        <ComposerMoreMenu more={more} tools={items} />
      ) : (
        <Menu
          label={t("Tools")}
          align="start"
          side="top"
          items={items}
          trigger={
            <Button
              size="sm"
              kind="ghost"
              aria-label={t("Tools")}
              title={t("Tools")}
              className="h-8! w-8 gap-1 px-0! aria-expanded:bg-hover touch:h-10! touch:w-10 @min-[24rem]/controls:mr-1 @min-[24rem]/controls:w-auto! @min-[24rem]/controls:px-2!"
            >
              <SlidersHorizontal size={16} aria-hidden className="@min-[24rem]/controls:hidden" />
              <span className="hidden @min-[24rem]/controls:inline">{t("Tools")}</span>
              <ChevronDown aria-hidden size={14} className="hidden @min-[24rem]/controls:inline" />
            </Button>
          }
        />
      )}
      {picking && element && <ElementPicker {...element} close={() => pick(false)} />}
      {meeting?.dialog}
      {teaching && (
        <Suspense>
          <TeachTask
            teacher={teach?.teacher}
            adapt={(prompt) => {
              teaching.adapt(prompt);
              setTeaching(undefined);
            }}
            close={() => setTeaching(undefined)}
            returnTo={teaching.returnTo}
          />
        </Suspense>
      )}
    </>
  );
}
