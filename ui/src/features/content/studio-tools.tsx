import {
  Camera,
  Ellipsis,
  Globe,
  History,
  Image,
  Link2,
  Mic,
  Scissors,
  SearchCheck,
  Sparkles,
} from "lucide-react";
import { useState } from "react";
import type { GenKind } from "@/contracts";
import { useHas, useHasAll, useOp } from "@/engine";
import { destinations } from "@/features/connections/catalog";
import { Add } from "@/features/connections/servers";
import websites from "@/features/websites";
import { t } from "@/i18n";
import { Button, ErrorNote, Popover } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { TOPICS } from "./common";
import type { CreationAccess } from "./navigation";

export type Start =
  "photo" | "carousel" | "campaign" | "tour" | "cut" | "video" | { kind: GenKind; provider?: string };

const atria = destinations.find((d) => d.name === "Atria");

export function StudioTools({ access, start }: { access: CreationAccess; start: (choice: Start) => void }) {
  const can = useCan();
  const owner = useOwner();
  const { photo, cut, project, generate } = access;
  const sites = useHasAll(websites.needs) && websites.needs.every(can);
  const [open, show] = useState(false);
  const [adding, add] = useState(false);
  function launch(choice: Start) {
    show(false);
    start(choice);
  }
  return (
    <>
      <Popover
        align="end"
        label={t("More tools")}
        open={open}
        onOpenChange={show}
        className="w-60 max-w-[calc(100vw-1rem)] divide-y divide-line p-1! [&_button]:justify-start"
        trigger={
          <Button size="sm" kind="ghost" icon={Ellipsis} aria-label={t("More tools")}>
            <span className="hidden @sm:inline">{t("More tools")}</span>
          </Button>
        }
      >
        <div className="grid py-1 empty:hidden">
          {photo && (
            <Button kind="ghost" icon={Image} onClick={() => launch("photo")}>
              {t("Photo editor")}
            </Button>
          )}
          {cut && (
            <Button kind="ghost" icon={Scissors} onClick={() => launch("cut")}>
              {t("Cut from words")}
            </Button>
          )}
          {project && (
            <Button kind="ghost" icon={Camera} onClick={() => launch("tour")}>
              {t("Walkthrough")}
            </Button>
          )}
        </div>
        <div className="grid py-1 empty:hidden">
          {generate && (
            <Button kind="ghost" icon={Mic} onClick={() => launch({ kind: "voice" })}>
              {t("Voiceover")}
            </Button>
          )}
          {generate && (
            <Button kind="ghost" icon={Sparkles} onClick={() => launch({ kind: "image" })}>
              {t("Make with AI")}
            </Button>
          )}
          {can("content.generations") && (
            <Button kind="ghost" icon={History} onClick={() => go("/content?view=generations")}>
              {t("Generations")}
            </Button>
          )}
        </div>
        <div className="grid py-1">
          <Button kind="ghost" icon={Link2} onClick={() => go("/content/links")}>
            {t("SEO link review")}
          </Button>
          <Button kind="ghost" icon={SearchCheck} onClick={() => go("/content/visibility")}>
            {t("AI answer visibility")}
          </Button>
          {sites && (
            <Button kind="ghost" icon={Globe} onClick={() => go(websites.path)}>
              {t("Websites")}
            </Button>
          )}
        </div>
        {owner && generate && (
          <Connections
            close={() => show(false)}
            onMake={() => launch({ kind: "video", provider: "higgsfield" })}
            onAdd={() => add(true)}
          />
        )}
      </Popover>
      {owner && generate && adding && atria && <Add initial={atria} onClose={() => add(false)} />}
    </>
  );
}

// Read setup only on demand. No prompt, upload or order is sent by opening this list.
function Connections({ close, onMake, onAdd }: { close: () => void; onMake: () => void; onAdd: () => void }) {
  const providers = useOp("content.providers", {}, { topics: [...TOPICS, "connections"] });
  const h = providers.data?.find((p) => p.id === "higgsfield" && p.kinds.includes("video"));
  const mcp = useHas("mcp.list");
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"], enabled: mcp });
  const add = useHas("mcp.add");
  const server = servers.data?.find(
    (s) =>
      s.state !== "removed" &&
      !s.account_of &&
      s.transport.kind === "http" &&
      s.transport.url.replace(/\/$/, "") === atria?.url,
  );
  return (
    <div className="grid py-1 empty:hidden">
      {providers.error ? (
        <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
      ) : (
        h?.connector && (
          <Button
            aria-description={t("Photo to video")}
            kind="ghost"
            onClick={() => {
              close();
              if (h.connected) onMake();
              else openPanel("connector", h.connector!);
            }}
          >
            {h.connected ? t("Use Higgsfield") : t("Connect Higgsfield")}
          </Button>
        )
      )}
      {mcp &&
        atria &&
        (servers.error ? (
          <ErrorNote error={servers.error} onRetry={() => void servers.refetch()} />
        ) : (
          servers.data &&
          (server || add) && (
            <Button
              aria-description={t("Ad research in chat")}
              kind="ghost"
              onClick={() => {
                close();
                if (server) openPanel("mcp", server.id);
                else onAdd();
              }}
            >
              {server ? t("Manage Atria") : t("Connect Atria")}
            </Button>
          )
        ))}
    </div>
  );
}
