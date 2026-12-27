import { workspaceName } from "@/engine/workspace-name";
import { useChosenWorkspace, useHas, useOp, useWorkspace } from "@/engine";
import { usePeople } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Row, Section, Waiting } from "@/kit";
import { go } from "@/shell/router";
import { DeviceSignOut } from "@/shell/sign-out";

/** Use the engine's filtered lists. No administrator lookup on a member's phone. */
export function DeviceAccess() {
  const workspace = useWorkspace();
  const [, choose] = useChosenWorkspace();
  const all = useOp("workspaces.list", {});
  const has = useHas("people.list");
  const { me, list, error, member } = usePeople(true);
  if (!me) return null;
  const owner = me.role === "owner";
  const self = list?.find((p) => p.device_id === me.device_id);
  const role = owner ? t("Owner") : me.role === "member" ? t("Member") : t("Viewer");
  const others = list?.filter((p) => p.device_id !== me.device_id);
  const spaces = all.data?.filter(
    (w) => w.state === "active" && (!me.workspaces || me.workspaces.includes(w.id)),
  );
  return (
    <Section
      title={t("Your access")}
      aside={
        owner ? (
          <Button size="sm" onClick={() => go("/settings/devices")}>
            {t("Manage devices")}
          </Button>
        ) : (
          <DeviceSignOut />
        )
      }
    >
      <div className="mt-2 space-y-3">
        <div>
          <p className="font-medium break-words">
            {self && <>{member(self.device_id)} · </>}
            {role}
          </p>
          <p className="text-sm text-fg2">
            {owner
              ? t("You can manage access and read every workspace, including personal spaces.")
              : me.role === "member"
                ? t("You can work with agents. Only an owner can change access or limits.")
                : t("You can read shared work. Ask the owner for member access to make changes.")}
          </p>
        </div>
        <div>
          <p className="font-medium">
            {t("Who else can see {name}?", { name: workspaceName(workspace, spaces) })}
          </p>
          <p className="text-sm text-fg2">
            {t("Owners can read all chats and files. Other devices with access are listed below.")}
          </p>
          {error ? (
            <ErrorNote error={error} />
          ) : !has && !owner ? (
            <p className="text-sm text-fg2">{t("The list of paired devices is unavailable.")}</p>
          ) : others ? (
            others.length > 0 ? (
              <List aria-label={t("Other devices with access")}>
                {others.map((p) => (
                  <Row
                    key={p.device_id}
                    title={member(p.device_id)}
                    meta={p.role === "member" ? t("Member") : t("Viewer")}
                  />
                ))}
              </List>
            ) : (
              <p className="text-sm text-fg2">{t("No other members or viewers here.")}</p>
            )
          ) : (
            <Waiting />
          )}
        </div>
        <div>
          <p className="font-medium">
            {me.workspaces ? t("Workspaces shared with you") : t("Every workspace, including new ones")}
          </p>
          {all.error ? (
            <ErrorNote error={all.error} onRetry={() => void all.refetch()} />
          ) : (
            <List aria-label={t("Your workspaces")}>
              {spaces?.map((w) => (
                <Row
                  key={w.id}
                  title={workspaceName(w, spaces)}
                  meta={w.id === workspace.id ? t("Open now") : undefined}
                  onOpen={w.id === workspace.id ? undefined : () => choose(w.id)}
                />
              ))}
            </List>
          )}
        </div>
      </div>
    </Section>
  );
}
