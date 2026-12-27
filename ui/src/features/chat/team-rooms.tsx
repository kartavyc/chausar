import { useEffect, useRef, useState } from "react";
import { UserRound, Users } from "lucide-react";
import { useChosenWorkspace, useEngine, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useRole } from "@/shell/role";
import { go } from "@/shell/router";

/** A switch opens the destination's own conversation. It carries no text,
 * history, attachments, agent choice or draft key across the boundary. */
export function TeamRooms({ current }: { current?: string }) {
  const ws = useWorkspace().id;
  const [, choose] = useChosenWorkspace();
  const engine = useEngine();
  const role = useRole();
  const supported = useHasAll(["people.team_rooms", "conversations.team_chat"]);
  const rooms = useOp(
    "people.team_rooms",
    {},
    { enabled: supported && (role === "member" || role === "viewer"), topics: ["devices", "workspaces"] },
  );
  const pair = rooms.data;
  const personal = ws === pair?.personal_id;
  const here = useOp(
    "conversations.team_chat",
    { team_id: pair?.team_id ?? "", personal },
    { enabled: !!pair && !!current },
  );
  const [busy, set] = useState<"team" | "me">();
  const [problem, fail] = useState<string>();
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  if (!pair || rooms.error || !supported) return null;
  const active = current && here.data?.id === current;
  const open = async (own: boolean) => {
    if (busy || (!own && active && !personal) || (own && active && personal)) return;
    const target = own ? pair.personal_id : pair.shared_id;
    set(own ? "me" : "team");
    fail(undefined);
    try {
      const check = async () => {
        const fresh = await engine.call("people.team_rooms", {}, { workspace: ws });
        if (
          !fresh ||
          fresh.team_id !== pair.team_id ||
          fresh.personal_id !== pair.personal_id ||
          fresh.shared_id !== pair.shared_id ||
          (own && fresh.needs_review)
        )
          throw Error();
      };
      await check();
      const chat = await engine.call(
        "conversations.team_chat",
        { team_id: pair.team_id, personal: own },
        { workspace: target },
      );
      if (!chat.id || chat.archived) {
        fail(
          chat.ambiguous
            ? t("Several starter chats match. Open the workspace and choose the right chat.")
            : chat.archived
              ? t("This chat is archived. Restore it in the destination workspace first.")
              : t("Ask the owner to check team chats in Phones and computers."),
        );
        return;
      }
      await check();
      if (!live.current) return;
      if (ws !== target) choose(target);
      go("/chat/" + chat.id, { replace: ws !== target });
    } catch {
      fail(t("Access may have changed. Check the workspace with the owner."));
    } finally {
      set(undefined);
    }
  };
  return (
    <div className="border-b border-line bg-inner px-3 py-2">
      <div
        className="flex flex-wrap items-center gap-2"
        role="group"
        aria-label={t("Team and personal chats")}
      >
        {([false, true] as const).map((own) => {
          const picked = !!active && own === personal;
          return (
            <Button
              key={String(own)}
              kind={picked ? "primary" : "plain"}
              size="sm"
              icon={own ? UserRound : Users}
              aria-pressed={picked}
              disabled={busy !== undefined || (own && pair.needs_review)}
              busy={busy === (own ? "me" : "team")}
              onClick={() => void open(own)}
            >
              {own ? t("My chat") : t("Team chat")}
            </Button>
          );
        })}
        <span className="text-xs text-fg2">{t("Owners can read both. Drafts stay in each chat.")}</span>
      </div>
      {pair.needs_review && (
        <p className="mt-1 text-sm text-fail" role="alert">
          {t("An earlier login can also read the personal workspace. Ask the owner to review access.")}
        </p>
      )}
      {problem && (
        <p className="mt-1 text-sm text-fail" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}
