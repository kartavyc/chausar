import { useEffect } from "react";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { dismissToast, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { FloatingPicture } from "./picture";

/** Connected owner screens, including phones, can rejoin while a request is pending.
 * Show no page title, address or agent-supplied instructions outside the tab. */
export function BrowserNotices() {
  const owner = useOwner();
  const workspace = useWorkspace().id;
  const tabs = useOp("browser.tabs", {}, { enabled: !!owner, topics: ["browser_tabs"] });
  const waiting = owner && !tabs.error ? tabs.data?.find((tab) => tab.state === "asked")?.id : undefined;
  useEffect(() => {
    if (!waiting) return;
    const notice = toast({
      about_key: "browser.take",
      title: t("An agent needs you to take over a tab."),
      tone: "needs",
      stay: true,
      action: { label: t("Open tab"), run: () => go("/browser?tab=" + encodeURIComponent(waiting)) },
    });
    return () => dismissToast(notice);
  }, [waiting, workspace]);
  return <FloatingPicture />;
}
