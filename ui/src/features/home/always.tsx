/** What Home keeps running while any screen is open. */
import { useHasAll } from "@/engine";
import { DesktopNoticeClicks } from "./notice-open";
import { NoticesPoll } from "./notices-poll";
import { DesktopNotices } from "./desktop-notices";
import { ReviewNotices } from "./review-notices";
import { FollowUpAlerts } from "./follow-ups";

export function Always() {
  // Tauri owns system notices, even if there are several windows or a dock.
  const central = useHasAll(["runs.notices", "notices.list"]);
  if (window.__TAURI__)
    return (
      <>
        <DesktopNoticeClicks />
        <FollowUpAlerts />
        <ReviewNotices />
      </>
    );
  return (
    <>
      {!central && <DesktopNotices />}
      <NoticesPoll />
      <FollowUpAlerts />
      <ReviewNotices />
    </>
  );
}
