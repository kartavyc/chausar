import { workspaceName } from "@/engine/workspace-name";
import { useState } from "react";
import type { Device, Role, Workspace } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog } from "@/kit";

/** Which workspaces a paired person sees: some by name, or every one (also those made later). */
export type Seeing = { every: boolean; workspaces: string[] };

/** Nothing ticked but the workspace the owner is in. */
export function useFirstSeeing(): Seeing {
  const here = useWorkspace();
  const protectedIds = useReserved();
  return { every: false, workspaces: protectedIds.has(here.id) ? [] : [here.id] };
}

function active(list: Workspace[] | undefined): Workspace[] {
  return (list ?? []).filter((w) => w.state === "active");
}

/** The sentence under the choice: what the person will see, in plain words. */
export function seesSentence(role: Role, s: Seeing, all: Workspace[]): string {
  if (role === "owner") return t("They will see every workspace and can do all you can.");
  if (s.every) return t("They will see every workspace, also the ones you make later.");
  const names = all.filter((w) => s.workspaces.includes(w.id)).map((w) => workspaceName(w, all));
  if (names.length === 0) return t("Choose at least one workspace.");
  const others = all.length - names.length;
  return others > 0
    ? t("They will see {names} and nothing of your other {n} workspaces.", {
        names: names.join(", "),
        n: others,
      })
    : t("They will see {names}.", { names: names.join(", ") });
}

/** What a device sees, for its row in the list. */
export function seesShort(d: Device, all: Workspace[]): string {
  if (d.role === "owner") return t("Every workspace");
  if (d.before_choosing) return t("Every workspace, as paired before you could choose");
  if (!d.workspaces) return t("Every workspace");
  const names = all.filter((w) => d.workspaces?.includes(w.id)).map((w) => workspaceName(w, all));
  return names.length ? names.join(", ") : t("No workspace");
}

function useReserved() {
  const teams = useOp("devices.teams", {}, { topics: ["devices"] });
  return new Set(teams.data?.flatMap((team) => [team.first_id, team.second_id]) ?? []);
}

/** Tick the workspaces, or every one. */
export function WorkspacePick({
  value,
  onChange,
  confirmed,
}: {
  value: Seeing;
  onChange: (s: Seeing) => void;
  confirmed?: string | null;
}) {
  const reserved = useReserved();
  const all = active(useOp("workspaces.list", {}).data);
  const tick = (id: string, on: boolean) =>
    onChange({
      every: false,
      workspaces: on ? [...value.workspaces, id] : value.workspaces.filter((w) => w !== id),
    });
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 font-medium">{t("Which workspaces they see")}</legend>
      {all.map((w) => (
        <Checkbox
          key={w.id}
          label={workspaceName(w, all)}
          checked={value.every || value.workspaces.includes(w.id)}
          disabled={
            value.every || (reserved.has(w.id) && confirmed !== w.id && !value.workspaces.includes(w.id))
          }
          onChange={(on) => tick(w.id, on)}
        />
      ))}
      <Checkbox
        label={t("Every workspace, also ones you make later")}
        checked={value.every}
        disabled={reserved.size > 0 && !value.every}
        onChange={(on) => onChange({ every: on, workspaces: value.workspaces })}
      />
      {reserved.size > 0 && (
        <p className="text-sm text-fg2">
          {t("Use the saved team to add a personal device. Owners always have full access.")}
        </p>
      )}
    </fieldset>
  );
}

/**
 * Change which workspaces a paired device sees. It is signed out and comes back seeing only those.
 * With `role`, the role changes in the same step, and only the open workspace starts ticked.
 */
export function ChangeWorkspaces({ d, role, onClose }: { d: Device; role?: Role; onClose: () => void }) {
  const all = active(useOp("workspaces.list", {}).data);
  const first = useFirstSeeing();
  const reserved = useReserved();
  const [value, setValue] = useState<Seeing>(
    role ? first : { every: !d.workspaces, workspaces: d.workspaces ?? [] },
  );
  const set = useAction("devices.set_workspaces", { onSuccess: onClose });
  const change = useAction("devices.set_role", { onSuccess: onClose });
  const save = {
    isPending: set.isPending || change.isPending,
    mutate: (v: { id: string } & Seeing) => (role ? change.mutate({ ...v, role }) : set.mutate(v)),
  };
  const ready = value.every
    ? !reserved.size
    : value.workspaces.length > 0 && !value.workspaces.some((id) => reserved.has(id) && d.team_room !== id);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("What {name} sees", { name: d.name })}
      width="sm"
      actions={
        <Button
          kind="primary"
          disabled={!ready}
          busy={save.isPending}
          onClick={() => save.mutate({ id: d.id, ...value })}
        >
          {t("Save")}
        </Button>
      }
    >
      <div className="flex flex-col gap-3">
        <WorkspacePick value={value} onChange={setValue} confirmed={d.team_room} />
        <p className="text-fg2">{seesSentence(role ?? d.role, value, all)}</p>
        <p className="text-fg2">{t("It reconnects at once and sees only what you chose.")}</p>
      </div>
    </Dialog>
  );
}
