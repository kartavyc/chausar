import type { Run, Wait } from "@/contracts";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { full, useNow } from "@/kit";
import { ProviderRecovery } from "./provider-recovery";
import { providerStatus } from "./provider-status";

export function ProviderWait({ run, wait }: { run: Run; wait: Wait }) {
  const { byId } = useWho();
  const now = useNow(true);
  const notice = providerStatus(run, wait, byId.get(run.agent_id)?.waiting, now);
  const at = wait.until;
  return (
    <>
      <span className="min-w-0 flex-1 basis-40 wrap-anywhere">
        {notice.text}
        {at != null && at > now && at <= 8.64e15 && notice.issue !== "limit" && (
          <span className="block text-xs text-fg2">{t("Next check at {time}", { time: full(at) })}</span>
        )}
      </span>
      {notice.issue !== "service" && <ProviderRecovery key={wait.id} id={notice.id} issue={notice.issue} />}
    </>
  );
}
