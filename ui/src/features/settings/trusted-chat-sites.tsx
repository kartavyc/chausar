import { useRef, useState } from "react";
import { useWorkspace } from "@/engine";
import { setChatSiteTrust, useChatLinkScope, useTrustedChatSites } from "@/features/chat/trusted-sites";
import { t } from "@/i18n";
import { Button, Section } from "@/kit";
import { SettingTarget } from "./target";

export function TrustedChatSites() {
  const workspace = useWorkspace();
  const scope = useChatLinkScope();
  return <Sites key={scope ?? workspace.id} scope={scope} workspace={workspace.name} />;
}

function Sites({ scope, workspace }: { scope: string | null; workspace: string }) {
  const sites = useTrustedChatSites(scope);
  const [removed, setRemoved] = useState<string>();
  const [failed, setFailed] = useState(false);
  const intro = useRef<HTMLParagraphElement>(null);
  return (
    <SettingTarget name="trusted-chat-sites" className="mb-10 last:mb-0">
      <Section title={t("Trusted chat sites")}>
        <p ref={intro} tabIndex={-1} className="mb-2 text-sm text-fg2">
          {t("These sites open from chat without a prompt for this login in {name} on this device.", {
            name: workspace,
          })}
        </p>
        {sites === null ? (
          <p className="text-sm text-fg2">{t("Saved sites are unavailable for this login.")}</p>
        ) : sites.length ? (
          <ul className="divide-y divide-line">
            {sites.map((origin) => (
              <li key={origin} className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2">
                <bdi dir="ltr" className="min-w-0 font-mono text-sm wrap-anywhere">
                  {origin}
                </bdi>
                <Button
                  size="sm"
                  aria-label={t("Remove trust for {site}", { site: origin })}
                  onClick={() => {
                    if (scope && setChatSiteTrust(scope, origin, false)) {
                      intro.current?.focus();
                      setFailed(false);
                      setRemoved(origin);
                    } else setFailed(true);
                  }}
                >
                  {t("Remove trust")}
                </Button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-fg2">{t("No trusted chat sites.")}</p>
        )}
        <p className="sr-only" role="status">
          {removed && t("Removed trust for {site}.", { site: removed })}
        </p>
        {failed && (
          <p role="alert" className="mt-2 text-sm text-fail">
            {t("Could not remove trust. Try again.")}
          </p>
        )}
      </Section>
    </SettingTarget>
  );
}
