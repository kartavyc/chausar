import { AtSign, BookOpen, ChevronDown, FolderOpen, Globe, Plug, Wrench } from "lucide-react";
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
