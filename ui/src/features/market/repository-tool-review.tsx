import type { McpServer } from "@/contracts";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Waiting } from "@/kit";
import { previous } from "../connections/plugin-folder";
import type { RepositoryTool, ToolResult } from "./repository-tools";

export function RepositoryTools({
  tools,
  servers,
  selected,
  choose,
  disabled,
}: {
  tools: RepositoryTool[];
  servers: McpServer[] | undefined;
  selected: ReadonlySet<string>;
  choose: (url: string, on: boolean) => void;
  disabled: boolean;
}) {
  return (
    <section className="space-y-2">
      <h3 className="font-medium">{t("Web tool servers")}</h3>
      <p className="text-sm text-fg2">
        {t("Match each address to the provider. A tool can receive workspace data when used.")}
      </p>
      {!servers && !disabled && <Waiting />}
      <ul className="divide-y divide-line">
        {tools.map((plan) => {
          const existing = servers && previous(servers, plan);
          return (
            <li key={plan.url} className="space-y-1 py-3">
              <p className="break-all text-sm" dir="ltr">
                {plan.url}
              </p>
              <p className="text-sm text-fg2">
                {plan.sse ? t("Legacy HTTP with SSE") : t("Streamable HTTP")}
              </p>
              {existing ? (
                <p className="text-sm text-fg2">{t("Already in Connections")}</p>
              ) : (
                <Checkbox
                  label={t("Add web tool at {host}", { host: plan.host })}
                  checked={selected.has(plan.url)}
                  disabled={disabled || !servers}
                  onChange={(on) => choose(plan.url, on)}
                />
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

export function RepositoryToolResult({ result, open }: { result: ToolResult; open: (id: string) => void }) {
  return (
    <li className="space-y-1.5 py-3">
      <p className="break-all font-medium" dir="ltr">
        {result.plan.url}
      </p>
      {result.kind === "saved" && (
        <>
          <p className="text-sm text-fg2">
            {t("Added. Use Connections to sign in or check available tools.")}
          </p>
          <Button size="sm" onClick={() => open(result.id)}>
            {t("Open tool server")}
          </Button>
        </>
      )}
      {result.kind === "failed" && <ErrorNote error={result.error} />}
      {result.kind === "uncertain" && (
        <p role="alert">{t("Could not confirm the addition. Check Connections before trying again.")}</p>
      )}
      {result.kind === "skipped" && (
        <p className="text-sm text-fg2">{t("Skipped because the batch stopped.")}</p>
      )}
    </li>
  );
}
