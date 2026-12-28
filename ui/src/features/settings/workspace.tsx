import { Learning } from "./learning";
import { SettingTarget } from "./target";
import { workspaceName } from "@/engine/workspace-name";
import { useState } from "react";
import { useAction, useChosenWorkspace, useHas, useOp, useWorkspace } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Facts, Field, Input, List, Row, Section, Select, confirm, toast } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { BusinessDetails } from "./business-details";
import { IncomingCallSettings } from "./incoming-calls";
import { TeamNaming, useTeamNaming } from "./team-naming";
import { MemberChatColourSetting } from "./chat-colour";

const currencies = ["INR", "USD", "EUR", "GBP", "AED", "SGD", "AUD", "CAD"];
const zones = [
  "Asia/Kolkata",
  "Asia/Dubai",
  "Asia/Singapore",
  "Europe/London",
  "Europe/Berlin",
  "America/New_York",
  "America/Los_Angeles",
  "Australia/Sydney",
];
const currencyName = (c: string) =>
  `${new Intl.DisplayNames(locale(), { type: "currency" }).of(c) ?? c} (${c})`;
/** "Kolkata, GMT+5:30", so nobody has to know the official name. */
const zoneName = (z: string) => {
  const city = z.split("/").at(-1)?.replaceAll("_", " ") ?? z;
  const offset = new Intl.DateTimeFormat("en", { timeZone: z, timeZoneName: "shortOffset" })
    .formatToParts(new Date())
    .find((p) => p.type === "timeZoneName")?.value;
  return offset ? `${city}, ${offset}` : city;
};
const withNow = (list: string[], ...now: string[]) => [...new Set([...now.filter(Boolean), ...list])];

export function WorkspaceSettings() {
  const ws = useWorkspace();
  // Currency, time zone and settings are the owner's to change (`workspaces.update`).
  const owner = useOwner();
  // A viewer reads the name and changes nothing.
  const mayUpdate = useMay("workspaces.update");
  const mayRename = useMay("team_names.rename");
  const hasNaming = useHas("team_names.status");
  const naming = useTeamNaming();
  const grant = !owner && naming.data?.can_rename ? naming.data.grant : null;
  const named = grant ? mayRename : mayUpdate && (owner || !hasNaming || naming.data === null);
  const [editingName, editName] = useState<{ name: string; original: string }>();
  const update = useAction("workspaces.update");
  const rename = useAction("team_names.rename");
  const archive = useAction("workspaces.archive");
  const restore = useAction("workspaces.restore");
  const all = useOp("workspaces.list", {});
  const [, choose] = useChosenWorkspace();
  const active = all.data?.filter((w) => w.state === "active") ?? [];
  const put = all.data?.filter((w) => w.state !== "active") ?? [];
  const away = async () => {
    const yes = await confirm({
      title: t("Archive {name}?", { name: workspaceName(ws, all.data) }),
      about: t("Its agents stop and it leaves the list. Nothing is deleted, and you can bring it back here."),
      action: t("Archive"),
    });
    const next = active.find((w) => w.id !== ws.id);
    if (yes && next) archive.mutate({ id: ws.id }, { onSuccess: () => choose(next.id) });
  };
  return (
    <>
      <TeamNaming status={naming} />
      <Section>
        <div className="flex flex-col gap-5">
          <SettingTarget name="workspace-name">
            <Field label={t("Name")}>
              <Input
                readOnly={!named}
                value={editingName?.name ?? ws.name}
                maxLength={80}
                onChange={(e) =>
                  editName({ name: e.target.value, original: editingName?.original ?? ws.name })
                }
                onBlur={() => {
                  const next = editingName?.name.trim();
                  if (!named || !next || next === editingName?.original) {
                    editName(undefined);
                    return;
                  }
                  const result = {
                    onSuccess: () => toast(t("Saved")),
                    onSettled: () => editName((current) => (current === editingName ? undefined : current)),
                  };
                  if (grant)
                    rename.mutate(
                      { grant_id: grant.id, name: next, expected_name: editingName?.original ?? ws.name },
                      result,
                    );
                  else update.mutate({ id: ws.id, name: next }, result);
                }}
              />
            </Field>
          </SettingTarget>
          <MemberChatColourSetting />
          {owner === false ? (
            <div>
              <Facts
                rows={[
                  [t("Currency"), currencyName(ws.currency)],
                  [t("Time zone"), zoneName(ws.timezone)],
                ]}
              />
              <p className="mt-2 text-sm text-mute">{t("Only the owner can change these.")}</p>
            </div>
          ) : (
            owner && (
              <>
                <SettingTarget name="currency">
                  <Field label={t("Currency")}>
                    <Select
                      value={ws.currency}
                      onChange={(currency) => update.mutate({ id: ws.id, currency })}
                      options={withNow(currencies, ws.currency).map((c) => ({
                        value: c,
                        label: currencyName(c),
                      }))}
                    />
                  </Field>
                </SettingTarget>
                <SettingTarget name="timezone">
                  <Field label={t("Time zone")}>
                    <Select
                      value={ws.timezone}
                      onChange={(timezone) => update.mutate({ id: ws.id, timezone })}
                      options={withNow(
                        zones,
                        ws.timezone,
                        Intl.DateTimeFormat().resolvedOptions().timeZone,
                      ).map((z) => ({ value: z, label: zoneName(z) }))}
                    />
                  </Field>
                </SettingTarget>
                <SettingTarget name="learning">
                  <Learning />
                </SettingTarget>
              </>
            )
          )}
        </div>
      </Section>
      <IncomingCallSettings />
      {owner && <BusinessDetails />}
      {owner && active.length > 1 && (
        <Button onClick={() => void away()} busy={archive.isPending}>
          {t("Archive this workspace")}
        </Button>
      )}
      {put.length > 0 && (
        <Section title={t("Archived")} className="mt-10">
          <List>
            {put.map((w) => (
              <Row
                key={w.id}
                title={workspaceName(w, put)}
                showActions
                actions={
                  owner && <Button onClick={() => restore.mutate({ id: w.id })}>{t("Bring back")}</Button>
                }
              />
            ))}
          </List>
        </Section>
      )}
    </>
  );
}
