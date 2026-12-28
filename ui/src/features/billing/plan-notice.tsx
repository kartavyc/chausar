import { useEffect, useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { useMay, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

// Count distinct days of use on this device, never messages, addresses or activity content.
// A random connection ID scopes the hint to the account that offered the service.
export function claimPlanNotice(storage: Pick<Storage, "getItem" | "setItem">, id: string, now: number) {
  const key = "chausar.plan-notice." + id;
  const day = Math.floor(now / 86_400_000);
  const saved = storage.getItem(key);
  if (saved === "seen") return false;
  const [previous = NaN, days = NaN] = (saved ?? "-1,0").split(",").map(Number);
  if (
    !Number.isSafeInteger(previous) ||
    previous >= day ||
    !Number.isSafeInteger(days) ||
    days < 0 ||
    days >= 14
  )
    return false;
  const due = days + 1 === 14;
  storage.setItem(key, due ? "seen" : [day, days + 1].join(","));
  return due;
}

export function PlanNotice() {
  const owner = useOwner();
  const allowed = useMay("billing.connection");
  if (!owner || !allowed) return null;
  return <OfferedPlan />;
}

function OfferedPlan() {
  // Only read the engine's local hint. The provider isn't contacted until the owner opens billing.
  const info = useOp("billing.connection", {}, { topics: ["billing", "devices"] });
  if (info.error || info.isFetching || !info.data?.commercial_plans) return null;
  return <Reminder key={info.data.id} id={info.data.id} />;
}

function Reminder({ id }: { id: string }) {
  const [shown, show] = useState(false);
  useEffect(() => {
    const onActive = () => {
      if (document.hidden || !document.hasFocus()) return;
      try {
        if (claimPlanNotice(localStorage, id, Date.now())) show(true);
      } catch {
        // When this device can't remember dismissal, leave the hint off.
      }
    };
    onActive();
    window.addEventListener("focus", onActive);
    document.addEventListener("visibilitychange", onActive);
    return () => {
      window.removeEventListener("focus", onActive);
      document.removeEventListener("visibilitychange", onActive);
    };
  }, [id]);
  if (!shown) return null;
  return (
    <aside
      className="flex items-center gap-3 border-b border-line px-4 py-2 text-sm"
      aria-label={t("Optional service plans")}
    >
      <p className="flex-1">
        {t("You can keep using Chausar without a paid service plan.")}{" "}
        <Link className="text-accent-text underline" to="/settings/billing" onClick={() => show(false)}>
          {t("Check commercial service plans")}
        </Link>
      </p>
      <Button size="sm" onClick={() => show(false)}>
        {t("Dismiss")}
      </Button>
    </aside>
  );
}
