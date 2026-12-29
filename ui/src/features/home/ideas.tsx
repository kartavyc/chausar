/**
 * Whether the starters lead Home: only in a workspace with nothing in it yet. Once there is a
 * conversation or a customer they fold into one quiet line that opens the same list.
 */
import { ChevronDown, ChevronUp } from "lucide-react";
import { type RefObject, useState } from "react";
import { t } from "@/i18n";
import { Button } from "@/kit";
import type { HomeBox } from "./ask";
import { Begin } from "./begin";

export function Ideas({ box }: { box: RefObject<HomeBox | null> }) {
  const [open, setOpen] = useState(false);
  const Icon = open ? ChevronUp : ChevronDown;
  return (
    <div className="mt-2">
      <Button kind="ghost" size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
        {t("Ideas to start with")}
        <Icon size={14} aria-hidden />
      </Button>
      {open && <Begin box={box} />}
    </div>
  );
}
