import { Bell, Monitor, Smartphone } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Segmented } from "@/kit";

// An illustration only. Never ask for a real task, chat title or permission here.
export function NoticeExample({ previews }: { previews: boolean }) {
  const [device, setDevice] = useState<"desktop" | "phone">("desktop");
  const phone = device === "phone";
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm font-medium">{t("Sample notice")}</span>
        <Segmented
          label={t("Preview size")}
          value={device}
          onChange={setDevice}
          options={[
            { value: "desktop", label: t("Desktop"), icon: <Monitor size={15} aria-hidden /> },
            { value: "phone", label: t("Phone"), icon: <Smartphone size={15} aria-hidden /> },
          ]}
        />
      </div>
      <div className="rounded-lg bg-press p-3">
        <div
          role="group"
          aria-label={t("Sample notice")}
          className={`mx-auto flex gap-3 rounded-xl border border-line bg-surface p-3 text-sm shadow-sm ${phone ? "max-w-64" : "max-w-md"}`}
        >
          <Bell className="mt-0.5 shrink-0 text-fg2" size={17} aria-hidden />
          <div className="min-w-0 flex-1 [overflow-wrap:anywhere]">
            <div className="flex flex-wrap justify-between gap-x-2">
              <span className="font-medium">{t("Chausar")}</span>
              <span className="text-mute">{t("Now")}</span>
            </div>
            {previews && <p className="mt-1 font-medium">{t("Work finished · Sample shop")}</p>}
            <p className="text-fg2">
              {previews ? t("Friday’s stock list") : t("Open Chausar to see the update.")}
            </p>
          </div>
        </div>
      </div>
      <p className="text-sm text-mute">
        {phone
          ? t("This is only a size preview. Nothing goes to a phone.")
          : t("This example uses made-up work. Your device controls how notices look.")}
      </p>
    </div>
  );
}
