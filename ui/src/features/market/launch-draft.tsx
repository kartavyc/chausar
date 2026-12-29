import { useState } from "react";
import { MessageSquarePlus } from "lucide-react";
import type { RequestedTool } from "@/contracts";
import type { DraftSkill } from "@/features/chat/use-here";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { go } from "@/shell/router";
import {
  type DraftStore,
  draftStore,
  hasContents,
  needsOriginalWindow,
  park,
  useDraftKey,
} from "@/features/chat/drafts";
import type { NewChatArea } from "@/features/chat/new-draft";
// Hand the normal composer only the engine-approved identity and an optional
// Chausar example. It rechecks the account, definition and effect before send.
export function Draft(
  props: { area: NewChatArea } & ({ request: RequestedTool; example?: string } | { skill: DraftSkill }),
) {
  const { area } = props;
  const skill = "skill" in props ? props.skill : undefined;
  const agent = "skill" in props ? props.skill.agent : props.request.agent_id;
  const destination = "/chat/new?with=" + encodeURIComponent(agent);
  const key = useDraftKey(area);
  const [conflict, setConflict] = useState<ReturnType<DraftStore["get"]>>();
  const [busy, setBusy] = useState(false);
  function open() {
    const source = draftStore(key);
    if (!conflict) source.refresh?.();
    const draft = source.get();
    if (needsOriginalWindow(draft) || window.__CHAUSAR_SCREEN__) {
      setBusy(true);
      return;
    }
    if (hasContents(draft) || draft.choice) {
      if (draft !== conflict) return setConflict(draft);
      park(source);
    }
    source.set((d) =>
      "skill" in props
        ? { ...d, skill: props.skill, text: "" }
        : { ...d, tool: props.request, text: props.example ?? "" },
    );
    go(destination);
  }
  return (
    <div
      className={
        skill ? "space-y-1 text-sm" : "sticky bottom-0 space-y-2 border-t border-line bg-surface py-2"
      }
    >
      {busy ? (
        <>
          <p role="status">{t("Finish or review the draft in New chat first.")}</p>
          <Button onClick={() => go(destination)}>{t("Review current draft")}</Button>
        </>
      ) : (
        <>
          {conflict && (
            <p role="status">
              {t("New chat already has a draft. You can set it aside before starting this one.")}
            </p>
          )}
          <Button
            size={skill ? "sm" : undefined}
            icon={skill ? undefined : MessageSquarePlus}
            kind={skill ? "plain" : "primary"}
            onClick={open}
          >
            {conflict ? t("Set aside and start draft") : skill ? t("Chat") : t("Try in chat")}
          </Button>
        </>
      )}
    </div>
  );
}
