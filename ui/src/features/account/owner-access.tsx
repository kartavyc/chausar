import { useState } from "react";
import { asError, type EngineError, useCall, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Waiting, confirm, full } from "@/kit";

export function OwnerAccess() {
  const available = useHasAll([
    "account.profile",
    "account.update_profile",
    "account.sessions",
    "account.revoke_session",
  ]);
  const [open, setOpen] = useState(false);
  if (!available) return null;
  return (
    <details onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary className="cursor-pointer py-2 font-medium">
        {t("Owner profile and connected devices")}
      </summary>
      {open && <OwnerForm />}
    </details>
  );
}
function OwnerForm() {
  const profile = useOp("account.profile", {}, { topics: ["account"] });
  const connections = useOp(
    "account.sessions",
    {},
    { topics: ["account", "account_sessions", "devices"], every: 30000 },
  );
  const [error, fail] = useState<EngineError>();
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const call = useCall();
  const current = profile.data;
  if (profile.error || connections.error)
    return <ErrorNote error={asError(profile.error || connections.error)} />;
  if (!current || !connections.data) return <Waiting />;
  const devices = connections.data.filter((s) => s.kind !== "email_session");
  async function run(task: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    fail(undefined);
    setSaved(false);
    try {
      await task();
    } catch (e) {
      fail(asError(e));
    } finally {
      await Promise.all([profile.refetch(), connections.refetch()]);
      setBusy(false);
    }
  }
  return (
    <div className="space-y-4 py-2">
      <form
        key={current.updated_at}
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          const data = new FormData(e.currentTarget);
          void run(async () => {
            await call("account.update_profile", {
              display_name: String(data.get("owner_name")).trim(),
              avatar_color: String(data.get("owner_colour")),
              avatar_url: current.avatar_url,
              expected_updated_at: current.updated_at,
            });
            setSaved(true);
          });
        }}
      >
        <p className="text-sm text-fg2">
          {t("This profile belongs to this server. It does not change your email sign-in.")}
        </p>
        <div className="flex flex-wrap items-end gap-3">
          <Field label={t("Owner display name")}>
            <Input
              name="owner_name"
              defaultValue={current.display_name}
              autoComplete="off"
              maxLength={80}
              required
              onChange={() => setSaved(false)}
            />
          </Field>
          <Field label={t("Profile colour")}>
            <input
              type="color"
              className="h-9 w-12 cursor-pointer"
              name="owner_colour"
              defaultValue={current.avatar_color}
              onChange={() => setSaved(false)}
            />
          </Field>
          <Button type="submit" busy={busy}>
            {t("Save owner profile")}
          </Button>
        </div>
        {saved && <p role="status">{t("Owner profile saved.")}</p>}
      </form>
      {error && <ErrorNote error={error} />}
      {devices.length === 0 ? (
        <p className="text-sm text-fg2">{t("No other devices have access.")}</p>
      ) : (
        <ul className="divide-y divide-line" aria-label={t("Devices with access")}>
          {devices.map((device) => (
            <li key={device.id} className="flex flex-wrap items-center justify-between gap-3 py-3">
              <div className="min-w-0 flex-1 basis-40 wrap-anywhere">
                <strong>{device.name}</strong>
                <p className="text-sm text-fg2">
                  {device.kind === "machine_token" ? t("Automation access") : device.platform} ·{" "}
                  {t("Added {date}", { date: full(device.created_at) })}
                </p>
                <p className="text-xs text-mute">{device.id}</p>
              </div>
              <Button
                disabled={busy}
                kind="danger"
                onClick={async () => {
                  if (
                    await confirm({
                      title: t("Disconnect {name}?", { name: device.name }),
                      about: t(
                        "This ends access for {id} immediately. A new invitation or token is needed to reconnect.",
                        { id: device.id },
                      ),
                      action: t("Disconnect now"),
                    })
                  ) {
                    await run(async () => {
                      await call("account.revoke_session", { session_id: device.id });
                    });
                  }
                }}
              >
                {t("End access")}
              </Button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
