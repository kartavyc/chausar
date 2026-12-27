import { Download } from "lucide-react";
import { useEffect, useState } from "react";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Facts, Section, Switch } from "@/kit";
import { useOwner } from "@/shell/role";
import { diagnostics, download, usageReport } from "./reports";
import { type Visits, storeName, visits } from "./visits";

export function UsageChoice({ setup = false }: { setup?: boolean }) {
  const owner = useOwner();
  return owner ? <Choice setup={setup} /> : null;
}

function Choice({ setup }: { setup: boolean }) {
  const [saved, setSaved] = useState<Visits | null>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const refresh = () => {
      void visits("read").then(setSaved, () => setFailed(true));
    };
    refresh();
    let channel: BroadcastChannel | undefined;
    try {
      channel = new BroadcastChannel(storeName);
      channel.onmessage = refresh;
    } catch {
      // Focus and export still read the current choice.
    }
    window.addEventListener("focus", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      channel?.close();
    };
  }, []);

  async function change(action: "enable" | "disable" | "clear" | "export") {
    setBusy(true);
    setFailed(false);
    try {
      const current = await visits(action === "export" ? "read" : action);
      setSaved(current);
      if (action === "export" && current) download(usageReport(current));
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={setup ? "mt-6 border-t border-line pt-5" : "pt-2"}>
      <Switch
        label={t("Count visits on this device")}
        hint={t(
          "Optional. Count how often owners open Home, Chat and Files across workspaces in this app or browser profile. No names, identifiers or content. Nothing is sent.",
        )}
        checked={!!saved}
        disabled={busy || saved === undefined}
        onChange={(on) => void change(on ? "enable" : "disable")}
      />
      <p className="mt-2 text-sm text-fg2">
        {setup
          ? t("Review or download counts in Settings under Privacy. Turning this off deletes them.")
          : t("Turning this off deletes the counts. Files you downloaded stay separate.")}
      </p>
      {failed && (
        <p className="mt-2 text-sm text-fail" role="alert">
          {t("Could not access the counts. Check device storage and reload to verify your choice.")}
        </p>
      )}
      {!setup && saved && (
        <>
          <Facts
            className="my-3"
            rows={[
              [t("Home"), saved.home],
              [t("Chat"), saved.chat],
              [t("Files"), saved.files],
            ]}
          />
          <div className="flex flex-wrap gap-2">
            <Button icon={Download} disabled={busy} onClick={() => void change("export")}>
              {t("Export anonymous counts")}
            </Button>
            <Button
              disabled={busy || !(saved.home || saved.chat || saved.files)}
              onClick={() => void change("clear")}
            >
              {t("Delete counts")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

export function Diagnostics() {
  const owner = useOwner();
  const has = useHas("system.health");
  const check = useAction("system.health");
  if (!owner || !has) return null;
  const report = check.data && diagnostics(check.data);
  return (
    <Section title={t("Diagnostics")}>
      <p className="mb-3 text-sm text-fg2">
        {t(
          "Check the engine version, database and failed jobs. The file contains only the results below. It excludes logs, usage counts and personal data.",
        )}
      </p>
      {report && (
        <Facts
          className="mb-3"
          rows={[
            [t("Version"), report.version ?? t("Unavailable")],
            [t("Database check"), report.database_ok ? t("Passed") : t("Needs attention")],
            [t("Any failed jobs?"), report.failed_jobs ? t("Yes") : t("No")],
          ]}
        />
      )}
      <div className="flex flex-wrap gap-2">
        <Button busy={check.isPending} onClick={() => check.mutate({})}>
          {report ? t("Check again") : t("Review diagnostics")}
        </Button>
        {report && (
          <Button icon={Download} onClick={() => download(report)}>
            {t("Export diagnostics")}
          </Button>
        )}
      </div>
    </Section>
  );
}
