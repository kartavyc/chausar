import type { ServerProtocol } from "@/contracts";
import { useOperations } from "@/engine";
import { t } from "@/i18n";

export const defaultProtocol: ServerProtocol = "chat_completions";

export function useServerProtocols() {
  const spec = useOperations().data?.get("providers.add")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return !!spec?.properties?.protocol;
}

const protocolNames = (): Record<ServerProtocol, string> => ({
  chat_completions: t("OpenAI Chat Completions"),
  responses: t("OpenAI Responses"),
  messages: t("Anthropic Messages"),
});

export const protocolPaths: Record<ServerProtocol, string> = {
  chat_completions: "/chat/completions",
  responses: "/responses",
  messages: "/messages",
};

export function protocolOptions() {
  const names = protocolNames();
  return (Object.keys(names) as ServerProtocol[]).map((value) => ({ value, label: names[value] }));
}

export const protocolLine = (protocol: ServerProtocol) =>
  t("Server protocol · {protocol}", { protocol: protocolNames()[protocol] });

export const keyFormat = (protocol: ServerProtocol) =>
  protocol === "messages"
    ? t("The key is sent in the {header} header.", { header: "x-api-key" })
    : t("The key is sent as a Bearer token.");
