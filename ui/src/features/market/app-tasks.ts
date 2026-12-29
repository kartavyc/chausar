import { t } from "@/i18n";
import type { serviceNames } from "./app-services";

type Name = (typeof serviceNames)[keyof typeof serviceNames][number];
type Task = { label: string; words: string; example: string };

// Search hints and editable examples only. Routes and actual tool lists come
// from the service manifests and the selected workspace account, respectively.
const tasks = new Map<string, Task>();
function suggest(names: Name[], label: string, words: string, example: string) {
  for (const name of names) tasks.set(name, { label, words, example });
}

suggest(
  ["Gmail", "Fastmail", "Superhuman Mail"],
  "Review email",
  "inbox replies mail ईमेल इनबॉक्स जवाब मेल",
  "List messages that need a reply. Ask which inbox and date range first. Leave every message unchanged.",
);
suggest(
  ["Google Calendar", "Calendly"],
  "Check appointments",
  "schedule meetings bookings कैलेंडर मीटिंग बुकिंग समय",
  "Ask which dates to check, then flag overlapping appointments. Do not book or change anything.",
);
suggest(
  ["HubSpot", "Pipedrive", "HighLevel", "Close", "Attio"],
  "Follow up with leads",
  "sales crm customer clients follow-up deals बिक्री ग्राहक लीड सौदे फॉलो",
  "Find leads waiting for a reply. Ask which list first, then suggest a next step for each. Do not contact anyone.",
);
suggest(
  ["Google Sheets", "Airtable"],
  "Review a spreadsheet",
  "sales report table rows spreadsheet हिसाब बिक्री रिपोर्ट शीट तालिका",
  "Ask which table to review, then flag missing or duplicate entries without editing it.",
);
suggest(
  ["Google Drive", "Dropbox"],
  "Find files",
  "shared folders documents फ़ाइल फाइल फ़ोल्डर दस्तावेज़",
  "Ask which folder and file name to look for. List likely matches without sharing or moving files.",
);
suggest(
  ["Buffer", "Postiz", "TryPost", "Typefully"],
  "Plan social posts",
  "social media schedule marketing सोशल मीडिया पोस्ट प्रचार",
  "Help me draft a week of posts for one audience. Ask who first. Leave them unpublished and unscheduled.",
);
suggest(
  ["Canva", "Picsart", "Google Slides"],
  "Prepare a design brief",
  "poster presentation slides design banner पोस्टर स्लाइड डिज़ाइन बैनर",
  "Ask about the audience and offer, then suggest a headline and a layout. Do not create or publish anything.",
);
suggest(
  ["Greenhouse", "Workable"],
  "Review job applications",
  "hiring candidates recruitment interviews नौकरी भर्ती उम्मीदवार इंटरव्यू आवेदन",
  "Ask which vacancy to review. Summarise application counts by stage without naming applicants.",
);
suggest(
  ["Fireflies.ai", "Otter.ai", "Fathom", "Granola"],
  "Review meeting notes",
  "transcripts action items minutes मीटिंग बैठक नोट्स",
  "Ask which meeting to review. List decisions and follow-ups with links to the notes.",
);
suggest(
  ["Trello", "ClickUp", "Todoist", "monday.com"],
  "Review overdue tasks",
  "projects deadlines pending work tasks काम प्रोजेक्ट समयसीमा बाकी",
  "Ask which project to review. Group late tasks by due date without changing assignments.",
);
suggest(
  ["Square", "RevenueCat", "Stripe"],
  "Review payments",
  "payments refunds invoices receipts bills भुगतान बिल रसीद पैसे रिफंड",
  "Ask which period to check. List payments and refunds separately by currency without making changes.",
);
suggest(
  ["Meta Ads", "Metricool"],
  "Review ad costs",
  "campaign budget advertising spend विज्ञापन बजट खर्च प्रचार",
  "Ask which campaign to review, then compare recorded costs by week. Do not change the budget.",
);

export const taskFor = (name: string) => tasks.get(name);

export function taskWords(name: string) {
  const task = taskFor(name);
  return task ? [task.label, t(task.label), task.words].join(" ") : "";
}
