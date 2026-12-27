import { Lock } from "lucide-react";
import type { ReactNode } from "react";
import { t } from "@/i18n";
import { Button, Empty, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";

/** A saved tab link and the panel beside a chat can both open without using the sidebar. */
export function OwnerBrowser({ children }: { children: ReactNode }) {
  const owner = useOwner();
  if (owner === undefined) return <Waiting />;
  if (!owner) return <BrowserDenied />;
  return children;
}

export function BrowserDenied() {
  return (
    <Empty
      icon={Lock}
      title={t("Only the owner can view browser sessions")}
      action={<Button onClick={() => go("/files")}>{t("Open Files")}</Button>}
    >
      {t("You can still open files shared in this workspace.")}
    </Empty>
  );
}

export function SharedFilesNote({ compact = false }: { compact?: boolean }) {
  if (compact)
    return (
      <p className="mt-2 shrink-0 text-xs text-fg2 narrow:mt-1">
        {t("Anyone in this workspace can see downloads and saved pictures.")}
      </p>
    );
  return (
    <p className="my-3 text-sm text-fg2">
      {t(
        "Anyone in this workspace can see downloads and pictures saved in Files, including pictures from browser notes.",
      )}
    </p>
  );
}
