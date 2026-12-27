import {
  Bot,
  ChartPie,
  Cpu,
  Funnel,
  LayoutDashboard,
  Target,
  Users,
  Wallet,
  Workflow,
  type LucideIcon,
} from "lucide-react";
import type { Widget } from "@/contracts";
import { cx } from "@/kit";

// Use the first card's actual subject even if the dashboard has been renamed or rearranged.
function look(query: unknown): [LucideIcon, string] {
  if (query && typeof query === "object") {
    const subject = "op" in query ? query.op : "type" in query ? query.type : null;
    switch (subject) {
      case "money.goal":
      case "invoice":
      case "expense":
        return [Wallet, "bg-sales-tint text-sales"];
      case "lead":
      case "opportunity":
        return [Funnel, "bg-accent-soft text-accent-text"];
      case "customer":
        return [Users, "bg-mkt-tint text-mkt"];
      case "dashboards.agent_work":
        return [Bot, "bg-prod-tint text-prod"];
      case "dashboards.ai_usage":
        return [Cpu, "bg-prod-tint text-prod"];
      case "dashboards.margins":
        return [ChartPie, "bg-sales-tint text-sales"];
      case "dashboards.conversion":
        return [Target, "bg-mkt-tint text-mkt"];
      case "dashboards.workflow_health":
        return [Workflow, "bg-accent-soft text-accent-text"];
    }
  }
  return [LayoutDashboard, "bg-accent-soft text-accent-text"];
}

export function DashboardMark({ first }: { first?: Widget }) {
  const [Icon, tone] = look(first?.query);
  return (
    <span className={cx("grid size-9 shrink-0 place-items-center rounded-lg", tone)}>
      <Icon size={19} aria-hidden />
    </span>
  );
}
