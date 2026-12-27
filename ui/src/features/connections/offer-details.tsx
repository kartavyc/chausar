import type { Transport } from "@/contracts";
import { t } from "@/i18n";
import { effectWords } from "./words";
import type { Output } from "@/engine";

type Tool = Output<"mcp.offers">[number]["tools"][number];

export function OfferTransport({ transport }: { transport: Transport }) {
  if (transport.kind === "http")
    return (
      <p dir="ltr" className="break-all text-fg2">
        {transport.url}
      </p>
    );
  return (
    <div dir="ltr" className="wrap-anywhere text-fg2">
      <p>{[transport.command, ...(transport.args ?? [])].join(" ")}</p>
      {transport.cwd && <p>{transport.cwd}</p>}
    </div>
  );
}

export function OfferDetails({ transport, tools }: { transport: Transport; tools: Tool[] }) {
  return (
    <div className="space-y-2">
      <OfferTransport transport={transport} />
      <h3 className="font-medium">{t("Offered tools")}</h3>
      <ul className="space-y-1">
        {tools.map((tool) => (
          <li key={tool.name} className="wrap-anywhere">
            <span className="font-medium">{tool.name}</span>
            {tool.description && <p className="text-fg2">{tool.description}</p>}
            <p className="text-sm text-fg2">
              {tool.effect ? effectWords(tool.effect) : t("Counts as sending until you choose.")}
            </p>
          </li>
        ))}
      </ul>
    </div>
  );
}
