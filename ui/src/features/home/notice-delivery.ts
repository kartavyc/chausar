import { useEffect, useState } from "react";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

export function useMuted(until: number) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const remaining = until - Date.now();
    if (!until) return;
    const timer = setTimeout(() => setNow(Date.now()), Math.max(0, remaining + 10));
    return () => clearTimeout(timer);
  }, [until]);
  return until > now;
}

export function canNotify() {
  const p = prefs.get();
  return (
    !window.__TAURI__ &&
    p.desktopNotices === true &&
    Number.isSafeInteger(p.noticesMutedUntil) &&
    p.noticesMutedUntil <= Date.now() &&
    typeof window.Notification === "function" &&
    Notification.permission === "granted"
  );
}

// Re-read privacy preferences at delivery. A pending request may outlive the setting.
export function browserNotice(title: string, body: string, tag: string, kind?: string) {
  if (!canNotify()) return;
  const p = prefs.get();
  const preview = p.noticePreviews === true;
  // Use the eligible notice kind, never a title, chat excerpt or raw task event.
  const sound = kind === "agent_done" ? p.finishedSound : p.noticeSound;
  try {
    return new Notification(preview ? title : "Chausar", {
      body: preview ? body : t("Open Chausar to see the update."),
      tag,
      silent: sound !== true,
    });
  } catch {
    // Some browsers expose Notification but require a service worker to show one.
    return;
  }
}
