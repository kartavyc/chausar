import { useState } from "react";
import { asError, type EngineError, useCall, useHas, useOp } from "@/engine";
import { CodeField, PersonCheck } from "@/features/account/code-fields";
import { checkPage } from "@/features/account/check-page";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Section, Select, confirm, full, useNow } from "@/kit";

import type { TeamNameAssignment, TeamNameTarget } from "@/contracts";
import { SettingTarget } from "./target";

export function useTeamNaming() {
  return useOp(
    "team_names.status",
    {},
    { every: 30_000, topics: ["account", "account_sessions", "devices", "team_names", "workspaces"] },
  );
}

type Query = ReturnType<typeof useTeamNaming>;

export function TeamNaming({ status }: { status: Query }) {
  const call = useCall();
  const canDecline = useHas("team_names.decline");
  const now = useNow(true);
  const [selected, selectDevice] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const info = status.data;
  if (!info) return null;
  const host = info.can_manage;
  const offer = info.offer && (info.offer.expires_at ?? 0) > now ? info.offer : null;
  const page = checkPage(info.check_url);

  async function run(action: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await action();
    } catch (caught) {
      setError(asError(caught));
    } finally {
      await status.refetch();
      setBusy(false);
    }
  }

  const create = (target: TeamNameTarget) =>
    run(async () => {
      const reviewed = await call("team_names.review", target);
      const yes = await confirm({
        title: t("Offer shared workspace naming?"),
        about: [
          t("{email} can rename {workspace} from {device} after accepting.", {
            email: reviewed.email,
            workspace: reviewed.workspace_name,
            device: reviewed.device_name,
          }),
          t(
            "The offer expires after 24 hours. You can cancel it or take back naming control from this computer.",
          ),
        ].join(" "),
        action: t("Make offer"),
      });
      if (yes) await call("team_names.offer", { target, review: reviewed.review });
    });

  if (!host && !offer && !info.grant && !error) return null;
  return (
    <SettingTarget name="shared-workspace-naming" className="mb-10 last:mb-0">
      <Section title={t("Shared workspace naming")}>
        <div className="space-y-3">
          <p className="text-fg2">
            {t(
              "This handoff grants permission to rename this shared workspace. The host owner keeps server and device administration.",
            )}
          </p>
          {info.grant && (
            <>
              <p>
                {t("Naming control is assigned to {email} on {device}.", {
                  email: info.grant.email,
                  device: info.grant.device_name,
                })}
              </p>
              {host && (
                <Button
                  busy={busy}
                  onClick={() =>
                    void run(async () => {
                      if (
                        await confirm({
                          title: t("Take back naming control?"),
                          about: t("This ends the previous naming grant and cancels any open offer."),
                          action: t("Take back naming control"),
                        })
                      )
                        await call("team_names.reclaim", { id: info.grant!.id });
                    })
                  }
                >
                  {t("Take back naming control")}
                </Button>
              )}
            </>
          )}
          {host && offer ? (
            <>
              <p>
                {t("Waiting for {email} on {device}. The offer expires on {date}.", {
                  email: offer.email,
                  device: offer.device_name,
                  date: full(offer.expires_at!),
                })}
              </p>
              <Button busy={busy} onClick={() => void run(() => call("team_names.cancel", { id: offer.id }))}>
                {t("Cancel naming offer")}
              </Button>
            </>
          ) : host && info.can_offer && info.devices.length > 0 ? (
            <form
              className="space-y-3"
              onSubmit={(e) => {
                e.preventDefault();
                const form = new FormData(e.currentTarget);
                const device = info.devices.find((d) => d.device_id === selected) ?? info.devices[0];
                if (device)
                  void create({ device_id: device.device_id, email: String(form.get("email")).trim() });
              }}
            >
              <Field label={t("Team member device")}>
                <Select
                  value={
                    info.devices.find((d) => d.device_id === selected)?.device_id ??
                    info.devices[0]?.device_id
                  }
                  onChange={selectDevice}
                  options={info.devices.map((d) => ({ value: d.device_id, label: d.device_name }))}
                />
              </Field>
              <Field label={t("Verified email account")}>
                <Input name="email" type="email" maxLength={254} required />
              </Field>
              <Button type="submit" busy={busy}>
                {t("Review naming offer")}
              </Button>
            </form>
          ) : host ? (
            <p className="text-fg2">
              {info.can_offer
                ? t("Connect a confirmed team member device before offering naming control.")
                : t("Sign in to the email account on this computer before offering a handoff.")}
            </p>
          ) : offer ? (
            <>
              <p>
                {t("The owner offered you naming control for {workspace}.", {
                  workspace: offer.workspace_name,
                })}
              </p>
              {page && (
                <AcceptOffer key={offer.id} offer={offer} page={page} run={run} busy={busy} now={now} />
              )}
              {canDecline && (
                <Button
                  kind="ghost"
                  busy={busy}
                  onClick={() =>
                    void run(async () => {
                      const yes = await confirm({
                        title: t("Decline naming offer?"),
                        about: t("This closes the offer to rename {workspace}.", {
                          workspace: offer.workspace_name,
                        }),
                        action: t("Decline offer"),
                      });
                      if (yes) await call("team_names.decline", { id: offer.id });
                    })
                  }
                >
                  {t("Decline naming offer")}
                </Button>
              )}
            </>
          ) : null}
          {error && <ErrorNote error={error} />}
        </div>
      </Section>
    </SettingTarget>
  );
}

function AcceptOffer({
  offer,
  page,
  run,
  busy,
  now,
}: {
  offer: TeamNameAssignment;
  page: URL;
  run: (action: () => Promise<unknown>) => Promise<void>;
  busy: boolean;
  now: number;
}) {
  const call = useCall();
  const [challenge, setChallenge] = useState<{ request_id: string; expires_at: number }>();
  const canAccept = challenge && challenge.expires_at > now;
  return (
    <>
      <p className="text-fg2">{t("Verify {email} to accept on this device.", { email: offer.email })}</p>
      {canAccept ? (
        <form
          className="space-y-3"
          key="accept"
          onSubmit={(e) => {
            e.preventDefault();
            const code = String(new FormData(e.currentTarget).get("code")).trim();
            e.currentTarget.reset();
            void run(() =>
              call("team_names.accept", { id: offer.id, request_id: challenge.request_id, code }),
            );
          }}
        >
          <CodeField email={offer.email} />
          <Button type="submit" kind="primary" busy={busy}>
            {t("Accept naming control")}
          </Button>
          <Button kind="ghost" disabled={busy} onClick={() => setChallenge(undefined)}>
            {t("Start again")}
          </Button>
        </form>
      ) : (
        <form
          className="space-y-3"
          key="request"
          onSubmit={(e) => {
            e.preventDefault();
            const proof = String(new FormData(e.currentTarget).get("proof")).trim();
            e.currentTarget.reset();
            void run(async () =>
              setChallenge(await call("team_names.request_code", { id: offer.id, proof })),
            );
          }}
        >
          {challenge && <p role="status">{t("The code has expired. Start again for a new one.")}</p>}
          <PersonCheck page={page} />
          <Button type="submit" busy={busy}>
            {t("Email me a code")}
          </Button>
        </form>
      )}
    </>
  );
}
