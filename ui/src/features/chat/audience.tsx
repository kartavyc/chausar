import { MoreAction, type ComposerMore } from "./composer-more";
import { workspaceName } from "@/engine/workspace-name";
import { ChevronDown, UserRound, Users } from "lucide-react";
import { createContext, use, useState } from "react";
import type { ChatAudience } from "@/contracts";
import { useChosenWorkspace, useHas, useOp, useWorkspace } from "@/engine";
import { usePeople } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, List, Row, Waiting } from "@/kit";
import { go } from "@/shell/router";

export const SingleRecipient = createContext(false);

export function useAudiences() {
  return useOp("people.audiences", {}, { topics: ["devices", "workspaces"], every: 60_000 });
}

function access(a: ChatAudience | undefined, owner: boolean) {
  if (!a) return t("Access not confirmed");
  if (a.pending_invite)
    return a.other_devices ? t("Shared workspace") + " · " + t("Open invitation") : t("Open invitation");
  if (!a.other_devices) return owner ? t("Owner devices only") : t("You and the owner");
  return t("Shared workspace");
}

/** A direct or side conversation still belongs to its workspace. Do not mistake its kind for privacy. */
export function Audience({ more }: { more?: ComposerMore }) {
  const single = use(SingleRecipient);
  const ws = useWorkspace();
  const [, choose] = useChosenWorkspace();
  const all = useOp("workspaces.list", {}, { topics: ["devices"] });
  const { me, list, member, error } = usePeople(true);
  const has = useHas("people.list");
  const available = useHas("people.audiences");
  const audience = useAudiences();
  const granted = (id: string) =>
    !me || audience.error ? undefined : audience.data?.find((a) => a.workspace_id === id);
  const here = granted(ws.id);
  const [open, set] = useState(false);
  // Workspace grants can narrow while the dialog is open. Never offer a workspace the
  // fresh audience check no longer returns, even if the workspace list is still cached.
  const others = all.error
    ? []
    : (all.data ?? []).filter(
        (w) => w.id !== ws.id && w.state === "active" && (!available || !!granted(w.id)),
      );
  const self = me?.role === "owner";
  const title = access(here, self) + " · " + workspaceName(ws, all.data);
  const detail = (a?: ChatAudience) => {
    if (!a) return t("Access not confirmed");
    const other =
      a.other_devices === 1 ? t("One other device") : t("{n} other devices", { n: a.other_devices });
    const readers = self ? t("Owner devices only") : t("You and the owner");
    return (
      (a.other_devices
        ? other + " · " + t("Owners can read")
        : a.pending_invite
          ? t("Owners can read")
          : readers) + (a.pending_invite ? " · " + t("Open invitation") : "")
    );
  };
  const compact =
    single &&
    self &&
    here &&
    !here.pending_invite &&
    !here.other_devices &&
    (!more || (all.data && !all.error && !others.length));
  const Icon = here && !here.pending_invite && !here.other_devices ? UserRound : Users;
  const change = (id: string) => {
    set(false);
    choose(id);
    go("/chat/new");
  };
  function review() {
    set(true);
    void all.refetch();
    if (available) void audience.refetch();
  }
  return (
    <>
      <MoreAction
        more={compact ? more : undefined}
        slot="audience"
        icon={Icon}
        label={t("Who can read this chat?")}
        hint={title}
        onSelect={review}
      >
        <button
          type="button"
          className="flex min-w-0 max-w-full items-center gap-1.5 rounded-md px-1 py-1 text-xs text-fg2 hover:bg-hover touch:min-h-10"
          onClick={review}
          aria-label={title + " · " + t("Who can read this chat?")}
          title={title + " · " + t("Who can read this chat?")}
        >
          <Icon size={14} className="shrink-0" aria-hidden />
          <span className={compact ? "sr-only" : "wrap-anywhere text-left"}>{title}</span>
          {!compact && <ChevronDown size={13} className="shrink-0" aria-hidden />}
        </button>
      </MoreAction>
      {open && (
        <Dialog
          open
          onOpenChange={set}
          title={t("Who can read this chat?")}
          about={t(
            "Everyone with access to {name} can read its chats, including side conversations. Choosing an agent only changes who replies.",
            { name: workspaceName(ws, all.data) },
          )}
          actions={<Button onClick={() => set(false)}>{t("Close")}</Button>}
        >
          <div className="space-y-4">
            <div>
              <p className="mb-1 font-medium">{t("Workspace access")}</p>
              <p className="text-sm text-fg2">
                {self ? t("You are the owner.") : t("The workspace owner can read this chat.")}{" "}
                {t("Devices with owner access can read every workspace. They are not listed here.")}
              </p>
              <p className="mt-1 text-sm text-fg2">
                {t("Anyone added later can read earlier chats and files.")}
              </p>
              {here?.pending_invite && (
                <p className="mt-2 text-sm font-medium">
                  {t("An unused invitation can give another device access.")}
                </p>
              )}
              {audience.error && <ErrorNote error={audience.error} onRetry={() => void audience.refetch()} />}
              {error ? (
                <ErrorNote error={error} />
              ) : list?.length ? (
                <List>
                  {list.map((p) => (
                    <Row
                      key={p.device_id}
                      title={member(p.device_id)}
                      sub={p.role === "owner" ? t("Owner") : p.role === "member" ? t("Member") : t("Viewer")}
                      meta={p.device_id === me?.device_id ? t("You") : undefined}
                    />
                  ))}
                </List>
              ) : list ? null : has || self ? (
                <Waiting />
              ) : (
                <p className="text-sm text-fg2">{t("The list of paired devices is unavailable.")}</p>
              )}
            </div>
            {all.error && <ErrorNote error={all.error} onRetry={() => void all.refetch()} />}
            {others.length > 0 && (
              <section aria-label={t("Switch workspace")}>
                <h3 className="font-medium">{t("Switch workspace")}</h3>
                <p className="mb-2 text-sm text-fg2">
                  {t("Start a new chat there. Messages and drafts stay here.")}
                </p>
                <List>
                  {others.map((w) => (
                    <Row
                      key={w.id}
                      title={workspaceName(w, all.data)}
                      sub={detail(granted(w.id))}
                      onOpen={() => change(w.id)}
                    />
                  ))}
                </List>
              </section>
            )}
            {self && (
              <Button
                onClick={() => {
                  set(false);
                  go("/settings/devices");
                }}
              >
                {t("Manage devices")}
              </Button>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}
