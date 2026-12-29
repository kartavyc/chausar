import { desktopChat } from "./history-layout";
import { Button, Menu } from "@/kit";
import { FirstChoices } from "./first-choice";
import {
  ChartNoAxesCombined,
  Workflow,
  FileText,
  ListChecks,
  Mail,
  Sprout,
  Calculator,
  ChevronDown,
  Images,
  UserRoundPlus,
} from "lucide-react";
import { useOwner } from "@/shell/role";
import { t } from "@/i18n";

export function Starting({
  write,
  preview,
}: {
  preview: boolean;
  write: (text: string, file?: boolean) => void;
}) {
  const owner = useOwner();
  const featured = [
    {
      icon: Sprout,
      direction: "income" as const,
      label: t("Grow my income"),
      text: t(
        "Ask me one question at a time about my work, skills and free time. Then suggest three things I could sell and how to test demand for each.",
      ),
    },
    {
      icon: Calculator,
      direction: "pricing" as const,
      label: t("Test my pricing"),
      text: t(
        "Help me test a price for my service. Ask for my price, costs, demand and capacity, then show the monthly estimate I can adjust here.",
      ),
    },
    {
      icon: Images,
      direction: "design" as const,
      label: t("Compare post ideas"),
      text: t(
        "Ask what I sell and who I want to reach. Show three different post designs here so I can choose one to edit. Leave them unpublished.",
      ),
    },
  ];
  const ideas = [
    {
      icon: ListChecks,
      label: t("Plan this week"),
      text: t(
        "Review my open tasks, deadlines and goals. Suggest an order for this week, who should do each step and how we will know it worked.",
      ),
    },
    {
      icon: ChartNoAxesCombined,
      label: t("Chart my results"),
      text: t(
        "Find my most recent business results. Show one useful trend as a chart, link to the records behind it and explain one decision it changes. If there is no data yet, ask me for a file.",
      ),
    },
    {
      icon: Workflow,
      label: t("Map a process"),
      text: t(
        "Ask which process I want to improve. Draw its steps and decision points as a flowchart here, then suggest one step Chausar could take over.",
      ),
    },
    {
      icon: FileText,
      label: t("Review a file"),
      file: true,
      text: t("Summarise the attached file, flag missing information and propose specific next steps."),
    },
    {
      icon: Mail,
      label: t("Catch up on email"),
      text: t(
        "Which emails from today need a reply? Group them by urgency, link to the originals and draft responses for my review. Send nothing.",
      ),
    },
  ];
  if (owner)
    ideas.push({
      icon: UserRoundPlus,
      label: t("Design a teammate"),
      text: t(
        "Help me create an agent. Ask what I want to delegate, then propose a teammate and a first assignment I can review here.",
      ),
    });
  if (desktopChat())
    return (
      <div className="mt-3 flex flex-wrap items-center gap-1">
        {featured.map(({ icon, label, text }) => (
          <Button key={label} kind="ghost" size="sm" icon={icon} title={text} onClick={() => write(text)}>
            {label}
          </Button>
        ))}
        <Menu
          trigger={
            <Button size="sm" kind="ghost" icon={ChevronDown}>
              {t("More ideas")}
            </Button>
          }
          items={ideas.map(({ icon, label, text, file }) => ({
            icon,
            label,
            onSelect: () => write(text, file),
          }))}
        />
      </div>
    );
  if (!preview) ideas.unshift(...featured);
  return (
    <div className="mt-4 flex flex-col gap-3">
      {preview && (
        <FirstChoices
          items={featured.map((idea) => ({
            label: idea.label,
            icon: idea.icon,
            direction: idea.direction,
            preview: idea.text,
            pick: () => write(idea.text),
          }))}
        />
      )}
      <div className="flex flex-wrap gap-2">
        {ideas.map(({ icon: Icon, label, text, file }) => (
          <button
            key={label}
            type="button"
            className="flex items-center gap-2 rounded-full border border-line-strong bg-surface px-3.5 py-2 text-sm text-fg2 hover:bg-accent-soft"
            onClick={() => write(text, file)}
          >
            <Icon size={15} aria-hidden className="text-accent-text" />
            {label}
          </button>
        ))}
      </div>
    </div>
  );
}
