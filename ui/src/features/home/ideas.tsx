/**
 * Whether the starters lead Home: only in a workspace with nothing in it yet. Once there is a
 * conversation or a customer they fold into one quiet line that opens the same list.
 */
import { ChevronDown, ChevronUp } from "lucide-react";
import { type RefObject, useState } from "react";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import type { ComposerHandle } from "@/features/chat/composer";
import { Begin, useNothingYet } from "./begin";

/** True only once we know there is no conversation and no customer yet. */
export function useEmptyWorkspace(): boolean {
  const talked = useNothingYet();
  const records = useHas("objects.query");
  const customers = useOp("objects.query", { type: "customer", limit: 1 });
  return talked && (!records || customers.data?.total === 0);
}

export function Ideas({ box }: { box: RefObject<ComposerHandle | null> }) {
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
