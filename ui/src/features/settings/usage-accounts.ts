import { accountMark } from "@/features/ai/catalogue";
import type { Provider } from "@/contracts";

// A service may have several sign-ins, even with identical display names.
// Filter in the current workspace before disambiguating any of them.
export function usageAccounts(list: Provider[]) {
  const connected = list.filter(
    (p) => p.connected && p.works_here !== false && (p.state === "ready" || p.state === "unhealthy"),
  );
  const labels = connected.map((p) => [p.name, p.account].filter(Boolean).join(" · "));
  return connected.map((provider, i) => {
    const label = labels[i]!;
    return {
      provider,
      label:
        labels.indexOf(label) === labels.lastIndexOf(label)
          ? label
          : [label, accountMark(provider.id, connected)].join(" · "),
    };
  });
}
