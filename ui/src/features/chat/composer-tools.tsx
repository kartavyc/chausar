import { AtSign, BookOpen, ChevronDown, FolderOpen, Plug } from "lucide-react";
import { t } from "@/i18n";
import { Button, Menu, type MenuItem } from "@/kit";
import { useMeetingNotes } from "./meetings";
import type { useSuggest } from "./suggest";

/** Keep dialogs outside the menu so closing it never discards a recording or a selection.
 * File and app shortcuts use the same permissions and pickers as the menu. */
export function ComposerTools({
  suggest,
  group,
  sending,
  voiceActive,
  addNotes,
}: {
  suggest: ReturnType<typeof useSuggest>;
  group: boolean;
  sending: boolean;
  voiceActive: boolean;
  addNotes: (words: string) => void;
}) {
  const meeting = useMeetingNotes(addNotes);
  const items: MenuItem[] = [
    suggest.browse && { label: t("Browse workspace"), icon: FolderOpen, onSelect: suggest.browse },
    suggest.skills.length > 0 && { label: t("Use a skill"), icon: BookOpen, items: suggest.skills },
    (group || suggest.canChoose) && {
      icon: AtSign,
      label: group ? t("Bring someone in") : t("Choose a file or tool"),
      disabled: sending,
      onSelect: () => suggest.open("@"),
    },
    suggest.connect && { label: t("Connect an app"), icon: Plug, onSelect: suggest.connect },
    meeting && { ...meeting.item, disabled: sending || voiceActive },
  ];
  if (!items.some(Boolean)) return null;
  return (
    <>
      <Menu
        label={t("Tools")}
        align="start"
        side="top"
        items={items}
        trigger={
          <Button size="sm" kind="ghost" className="gap-1 px-2">
            {t("Tools")} <ChevronDown aria-hidden size={14} />
          </Button>
        }
      />
      {meeting?.dialog}
    </>
  );
}
