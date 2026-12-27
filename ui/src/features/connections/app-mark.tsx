import {
  AudioLines,
  BookOpen,
  Bot,
  Database,
  CalendarDays,
  CircleDollarSign,
  FileText,
  Film,
  Globe,
  Image,
  Mail,
  MessageCircle,
  Sheet,
  type LucideIcon,
  Plug,
} from "lucide-react";
const groups: [string[], LucideIcon, string][] = [
  [["gmail", "outlook", "email"], Mail, "text-sales bg-sales-tint"],
  [["gcal", "outlook_calendar", "google_calendar"], CalendarDays, "text-mkt bg-mkt-tint"],
  [
    ["whatsapp", "whatsapp_device", "slack", "discord", "telegram", "facebook_page", "lark"],
    MessageCircle,
    "text-prod bg-prod-tint",
  ],
  [["sheets", "google_sheets"], Sheet, "text-prod bg-prod-tint"],
  [["stripe", "razorpay"], CircleDollarSign, "text-accent-text bg-accent-soft"],
  [["monid", "firecrawl", "exa", "github"], Globe, "text-sales bg-sales-tint"],
  [["mem0", "neon"], Database, "text-mkt bg-mkt-tint"],
  [["hindsight", "svelte"], BookOpen, "text-sales bg-sales-tint"],
  [["notion"], FileText, "text-fg2 bg-wash"],
  [["instagram", "fal", "replicate"], Image, "text-mkt bg-mkt-tint"],
  [["higgsfield"], Film, "text-mkt bg-mkt-tint"],
  [["elevenlabs"], AudioLines, "text-sales bg-sales-tint"],
  [["openai", "gemini"], Bot, "text-prod bg-prod-tint"],
];
export function AppMark({ id }: { id: string }) {
  const group = groups.find(([ids]) => ids.includes(id));
  const Icon = group?.[1] ?? Plug;
  return (
    <span
      aria-hidden
      className={"grid size-9 place-items-center rounded-xl " + (group?.[2] ?? "bg-wash text-fg2")}
    >
      <Icon size={18} />
    </span>
  );
}
