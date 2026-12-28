import { useState } from "react";
import { useCurrentServer, useEngine, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Section, Time } from "@/kit";
import { PrivateNetwork } from "@/shell/private-network";
import { InstallApp } from "@/shell/install";
import { SettingTarget } from "./target";

export function DeviceConnection() {
  const server = useCurrentServer();
  const status = useStatus();
  const engine = useEngine();
  const [result, setResult] = useState<{ ms: number; at: number; connection: typeof status } | null>(null);
  const [checking, setChecking] = useState(false);
  const connected = status.state === "online";
  const test = async () => {
    setChecking(true);
    const ms = await engine.checkConnection();
    setResult(ms === null ? null : { ms, at: Date.now(), connection: status });
    setChecking(false);
  };
  return (
    <SettingTarget name="device-connection" className="mb-10 last:mb-0">
      <Section title={t("Connection on this device")}>
        <div className="mt-3 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="min-w-0 break-all">
              {connected
                ? t("Connected to {name}", { name: t(server.name) })
                : t("Waiting for {name}", { name: t(server.name) })}
            </p>
            {connected && (
              <Button busy={checking} onClick={() => void test()}>
                {t("Check connection")}
              </Button>
            )}
          </div>
          {result && result.connection === status && (
            <p className="text-sm text-fg2" role="status">
              {t("Chausar answered in {n} ms", { n: result.ms })} · <Time at={result.at} />
            </p>
          )}
          <p className="text-sm text-fg2">
            {t(
              "If you lose the connection, keep this page open to read it. Reopening private work requires a connection.",
            )}
          </p>
          {window.__CHAUSAR__ && (
            <SettingTarget name="private-network">
              <PrivateNetwork />
            </SettingTarget>
          )}
          <InstallApp />
        </div>
      </Section>
    </SettingTarget>
  );
}
