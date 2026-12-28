const checkProgram = "Check the installation, program permissions and working folder.";
const checkProtocol = "Check that the program is set up as an MCP server using standard input and output.";
const checkSetup = "Check the tool server's setup and try again in Connections.";
const previous = "The tool server failed its last check.";

// Older engines may include process output in last_error. Accept fixed diagnoses only.
const recovery = new Map([
  ["The tool server program could not be found.", checkProgram],
  ["The tool server program could not be started.", checkProgram],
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
import type { McpServer } from "@/contracts";

export function canReviewStartup(server: McpServer) {
  return (
    server.transport.kind === "stdio" &&
    server.enabled &&
    !server.restricted &&
    !server.asking &&
    server.offered?.current !== false
  );
}
