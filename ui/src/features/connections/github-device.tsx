import { useLayoutEffect, useRef, useState } from "react";
import { ArrowUpRight } from "lucide-react";
import type { McpServer } from "@/contracts";
import { useCall, useHasAll, type Output } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";
import { githubDeviceUrl } from "./browser-route";

type Prompt = Output<"mcp.device_start">;
type State = "idle" | "starting" | "expired" | "denied" | "failed" | "cancelled" | "authorized" | Prompt;

// Keep the code out of the query cache, browser history, clipboard and storage.
// Each timer and late reply belongs only to the panel that requested this code.
export function GitHubDevice({
  server,
  disabled,
  refresh,
}: {
  server: McpServer;
  disabled: boolean;
  refresh: () => Promise<unknown>;
}) {
  const call = useCall();
  const supported = useHasAll(["mcp.device_start", "mcp.device_poll", "mcp.device_cancel"]);
  const id = server.id;
  const [client, setClient] = useState("");
  const [state, setState] = useState<State>("idle");
  const current = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => current.current?.abort(), [call, id]);

  function cancelSignIn() {
    current.current?.abort();
    current.current = null;
    setState("cancelled");
  }

  async function begin() {
    if (disabled || current.current || !client.trim()) return;
    const run = new AbortController();
    const signal = run.signal;
    current.current = run;
    setState("starting");
    let pollTimer: number;
    let expiry: number;
    function finish(result: State) {
      if (signal.aborted) return;
      current.current = null;
      run.abort();
      setState(result);
    }
    try {
      const prompt = await call("mcp.device_start", { id, client_id: client.trim() });
      const input = { id, attempt: prompt.attempt };
      const cancel = () => {
        window.clearTimeout(pollTimer);
        window.clearTimeout(expiry);
        void call("mcp.device_cancel", input).catch(() => {});
      };
      if (signal.aborted) return cancel();
      signal.addEventListener("abort", cancel, { once: true });
      if (
        prompt.verification_uri !== githubDeviceUrl ||
        !/^[A-Z0-9]{4}-[A-Z0-9]{4}$/.test(prompt.user_code) ||
        !/^[a-zA-Z0-9]{32}$/.test(prompt.attempt) ||
        !Number.isSafeInteger(prompt.expires_in) ||
        prompt.expires_in > 900 ||
        prompt.expires_in <= 0
      )
        return finish("failed");

      function schedule(interval: number) {
        if (!Number.isSafeInteger(interval) || interval < 1 || interval > 900) return finish("failed");
        pollTimer = window.setTimeout(async () => {
          if (signal.aborted) return;
          try {
            const answer = await call("mcp.device_poll", input);
            if (signal.aborted) return;
            if (answer.status === "pending") return schedule(answer.interval);
            signal.removeEventListener("abort", cancel);
            window.clearTimeout(expiry);
            finish(answer.status);
            if (answer.status === "authorized") void refresh();
          } catch {
            finish("failed");
          }
        }, interval * 1000);
      }
      setState(prompt);
      expiry = window.setTimeout(() => finish("expired"), prompt.expires_in * 1000);
      schedule(prompt.interval);
    } catch {
      finish("failed");
    }
  }

  if (!supported) return null;
  if (state === "authorized") return <p role="status">{t("Signed in")}</p>;
  if (typeof state === "object") {
    return (
      <div className="space-y-3 rounded-md border border-line p-3" aria-live="polite">
        <p>
          {t("Check the GitHub account and permissions before approving access for {name}.", {
            name: server.title,
          })}
        </p>
        <p dir="ltr" className="break-all font-medium">
          {githubDeviceUrl}
        </p>
        <code className="block select-all text-xl tracking-wider" dir="ltr">
          {state.user_code}
        </code>
        <p className="text-sm text-fg2">
          {t("Enter this code only on that page. It is valid for {n} seconds. Keep this panel open.", {
            n: state.expires_in,
          })}
        </p>
        <p role="status">{t("Waiting for sign-in")}</p>
        <div className="flex flex-wrap gap-2">
          <Button
            kind="primary"
            icon={ArrowUpRight}
            onClick={() => window.open(githubDeviceUrl, "_blank", "noopener,noreferrer")}
          >
            {t("Open GitHub")}
          </Button>
          <Button onClick={cancelSignIn}>{t("Cancel")}</Button>
        </div>
      </div>
    );
  }
  return (
    <div className="space-y-3">
      <p>
        {t(
          "GitHub will ask for read and write access to repositories, including private ones, and permission to read organization membership.",
        )}
      </p>
      <Field
        label={t("GitHub OAuth app client ID")}
        hint={t(
          "Use your own app with device flow enabled in GitHub developer settings. Never enter an app secret.",
        )}
      >
        <Input
          autoComplete="off"
          maxLength={128}
          value={client}
          disabled={state === "starting"}
          onChange={(e) => setClient(e.target.value)}
        />
      </Field>
      {state === "failed" && (
        <p role="alert">{t("Could not sign in to GitHub. Check the client ID and try again.")}</p>
      )}
      {state === "denied" && <p role="status">{t("GitHub access was denied.")}</p>}
      {state === "expired" && <p role="status">{t("The GitHub code expired.")}</p>}
      {state === "cancelled" && <p role="status">{t("Sign-in was cancelled")}</p>}
      <Button
        kind="primary"
        busy={state === "starting"}
        disabled={disabled || !client.trim()}
        onClick={() => void begin()}
      >
        {state === "idle" || state === "starting" ? t("Get a GitHub code") : t("Get a new code")}
      </Button>
      {state === "starting" && <Button onClick={cancelSignIn}>{t("Cancel")}</Button>}
    </div>
  );
}
