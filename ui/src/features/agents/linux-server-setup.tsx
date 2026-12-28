import { Copy } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button } from "@/kit/button";

const target = "your-user@server.example";
const address = "http://127.0.0.1:4690";
const invitationPrefix = `${address}/pair#code=`;

export function LinuxServerSetup() {
  const start = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => start.current?.focus(), []);

  return (
    <div className="space-y-4 text-sm">
      <section aria-labelledby="linux-server-requirements" className="rounded-lg bg-inner p-3">
        <h3 ref={start} tabIndex={-1} id="linux-server-requirements" className="font-semibold">
          {t("Before you start")}
        </h3>
        <ul className="mt-2 list-disc space-y-1 pl-5">
          <li>
            {t(
              "Use a Linux server you administer with systemd, curl and an x86_64 or arm64 processor. Your SSH login and sudo must work without prompts for deploy.",
            )}
          </li>
          <li>
            {t(
              "On this computer, have the Chausar CLI with deploy, OpenSSH (ssh and scp), and curl. Run deploy from the Chausar source folder with {playbooks}, built app pages in {ui}, and the matching binary at {binary} (x86_64 or aarch64). Use --ui or --binary if your build uses other paths.",
              { playbooks: "playbooks/", ui: "ui/dist/", binary: "dist/chausar-<arch>-linux-musl" },
            )}
          </li>
        </ul>
      </section>

      <ol className="list-decimal space-y-5 pl-5 marker:font-semibold">
        <li className="space-y-2">
          <h3 className="font-semibold">{t("Install from your terminal")}</h3>
          <p>
            {t(
              "Replace {target} with your verified SSH login in each command. For a custom SSH port, use --port with Chausar deploy and -p with ssh.",
              { target },
            )}
          </p>
          <p>{t("First preview the planned SSH and SCP commands locally.")}</p>
          <Command label={t("Preview install")} command={`chausar deploy ${target} --dry-run`} />
          <p>
            {t(
              "Run the install for a new server. It starts the service on the Linux server’s loopback address and prints a one-time owner code after its checks. If you already deployed Chausar with these defaults, make a fresh code below.",
            )}
          </p>
          <Command label={t("Install Chausar")} command={`chausar deploy ${target}`} />
        </li>

        <li className="space-y-2">
          <h3 className="font-semibold">{t("Open and check the SSH tunnel")}</h3>
          <p>
            {t(
              "Run this in a separate terminal on this computer and keep it open while using the server. Use a different local port for each server. If 4690 is taken or belongs to another saved login, use a free local port in the tunnel, health check and invitation link. Keep the server port at 4680 for the default install.",
            )}
          </p>
          <Command
            label={t("Open SSH tunnel")}
            command={`ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:4690:127.0.0.1:4680 ${target}`}
          />
          <p>
            {t(
              "From another terminal on this computer, check for a response with {ok} and the Chausar version.",
              {
                ok: '"ok":true',
              },
            )}
          </p>
          <Command
            label={t("Check health through the tunnel")}
            command={`curl --noproxy 127.0.0.1 -fsS --max-time 5 ${address}/health`}
          />
          <details className="rounded-md border border-line p-3">
            <summary className="cursor-pointer font-medium">{t("If the health check fails")}</summary>
            <div className="mt-2 space-y-2">
              <p>
                {t(
                  "Check that the tunnel stayed open and forwards to the intended server. On the Linux server, check the service status and logs before retrying the tunnel health check.",
                )}
              </p>
              <Command
                label={t("Check service status")}
                command="sudo systemctl status chausar.service --no-pager"
              />
              <Command
                label={t("Read service logs")}
                command="sudo journalctl -u chausar.service -n 50 --no-pager"
              />
            </div>
          </details>
        </li>

        <li className="space-y-2">
          <h3 className="font-semibold">{t("Join with your owner invitation")}</h3>
          <p>
            {t(
              "After the health check passes, add the code from deploy to the end of this link prefix. Use your tunnel’s local port. Paste the full link in Join by invitation, then review the owner access and confirm there.",
            )}
          </p>
          <p className="break-all font-mono">
            <code>{invitationPrefix}</code>
          </p>
          <p>
            {t(
              "The code works once within 10 minutes and grants full administrative access to all workspaces on that server. Keep it private. Use Phones and computers on the server to invite others with their own access.",
            )}
          </p>
          <details className="rounded-md border border-line p-3">
            <summary className="cursor-pointer font-medium">{t("Get a new code or check the name")}</summary>
            <div className="mt-2 space-y-2">
              <p>
                {t(
                  "If the code expired or was used, run this in a terminal on the Linux server. Use the new code with your tunnel address. If this desktop already has a login for this server, open the existing login.",
                )}
              </p>
              <Command
                label={t("Make a new owner code")}
                command="sudo -u chausar /opt/chausar/bin/chausar --home /var/lib/chausar pair --role owner --name 'Owner computer' --minutes 10"
              />
              <p>
                {t(
                  "The computer picker shows the tunnel address. Owner computer is this desktop’s device name on the server. Rename it under Settings, Phones and computers on the server.",
                )}
              </p>
            </div>
          </details>
        </li>
      </ol>
    </div>
  );
}

function Command({ label, command }: { label: string; command: string }) {
  const [feedback, setFeedback] = useState<"copied" | "manual">();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(command);
      setFeedback("copied");
    } catch {
      setFeedback("manual");
    }
  };
  return (
    <div className="rounded-md border border-line bg-inner p-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-medium">{label}</span>
        <Button
          size="sm"
          icon={Copy}
          aria-label={t("Copy {name}", { name: label })}
          onClick={() => void copy()}
        >
          {t("Copy")}
        </Button>
      </div>
      <pre className="mt-2 select-text font-mono text-xs leading-5 wrap-anywhere whitespace-pre-wrap">
        <code>{command}</code>
      </pre>
      <p role="status" className="text-fg2">
        {feedback === "copied" && t("Copied")}
        {feedback === "manual" && t("Select the command and copy it manually.")}
      </p>
    </div>
  );
}
