import type { McpServer } from "@/contracts";
import { t } from "@/i18n";

const checkProgram = "Check the installation, program permissions and working folder.";
const checkProtocol = "Check that the program is set up as an MCP server using standard input and output.";
const checkSetup = "Check the tool server's setup and try again in Connections.";
const previous = "The tool server failed its last check.";

// Older engines may include process output in last_error. Accept fixed diagnoses only.
const recovery = new Map([
  ["The tool server program could not be found.", checkProgram],
  ["The tool server program could not be started.", checkProgram],
  [
    "This computer denied permission to start the tool server.",
    "Check whether you can run this program and open its working folder.",
  ],
  [
    "The installed tool server program is missing or has changed.",
    "Review the tool server and its replacement program again.",
  ],
  ["The tool server closed its connection before answering.", checkProtocol],
  ["The tool server did not complete the MCP startup exchange.", checkProtocol],
  ["The tool server did not answer the MCP startup request within 30 seconds.", checkProtocol],
  ["The tool server connected but could not list its tools.", checkSetup],
  ["The tool server connected but did not list its tools in time.", checkSetup],
  ["This tool declares invalid routing headers.", checkSetup],
  [previous, checkSetup],
]);

export function startupRecovery(message: string | null | undefined) {
  if (!message) return;
  const advice = recovery.get(message);
  return advice ? { message, recovery: advice } : undefined;
}

export const previousStartupFailure = { message: previous, recovery: checkSetup };

export function canReviewStartup(server: McpServer) {
  return (
    server.transport.kind === "stdio" &&
    server.enabled &&
    !server.restricted &&
    !server.asking &&
    server.offered?.current !== false
  );
}

// Never display a persisted HTTP error or a failed check verbatim. In particular,
// a transport outage must not tell the owner to discard a working sign-in.
export function checkFailure(s: McpServer, error?: { message: string; code: string } | null) {
  if (!s.enabled || s.restricted || s.asking || s.offered?.current === false) return;
  if (s.state !== "failed" && !s.reconnect_epoch && !error) return;
  const message = error?.message ?? s.last_error;
  if (s.transport.kind === "stdio") return startupRecovery(message) ?? previousStartupFailure;
  if (message === "The tool server refused access to this account.") {
    return {
      message,
      recovery: "Check which account has access with the server owner, then retry the check.",
    };
  }
  if (
    message === "The tool server connected but could not list its tools." ||
    message === "The tool server connected but did not list its tools in time." ||
    message === "This tool declares invalid routing headers." ||
    message === "Use Streamable HTTP for tools that require routing headers."
  ) {
    return { message, recovery: checkSetup };
  }
  if (
    message === `Could not reach ${s.title}.` ||
    message === `${s.title} did not start within 30 seconds.`
  ) {
    return { message, recovery: t("Check the address and network connection, then retry the check.") };
  }
  const login =
    error?.code === "auth_required" ||
    s.reconnect_epoch ||
    message === `${s.title} needs you to sign in.` ||
    message === `The sign-in to ${s.title} has expired.`;
  if (!login) return previousStartupFailure;
  return {
    message: t("The server could not verify this account."),
    recovery: s.signed_in
      ? t("Sign out, then sign in again to restore access.")
      : Object.keys(s.transport.headers ?? {}).length
        ? s.account_of
          ? t("Check this account’s token with the service, then retry the check.")
          : t("Check the address and key. Add a new account with a fresh token or replace this connection.")
        : t("Check the address or sign in, then retry the check."),
  };
}

export function emptyTools(s: McpServer) {
  if (s.state === "added") return t("Check the server to see what it offers.");
  if (s.state !== "ready") return;
  if (s.withheld?.length) return t("All listed tools are blocked. Choose tools to allow access.");
  if (s.not_offered?.length) return;
  return s.transport.kind === "http"
    ? t(
        "The server listed no tools for agents. Check the account and the service’s tool settings, then check again.",
      )
    : t(
        "The program listed no tools for agents. Check which tools are enabled in the program, then check again.",
      );
}
