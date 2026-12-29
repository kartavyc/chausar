import { t } from "@/i18n";
import { matchesApp, type AppGuide } from "./app-catalog";
import { taskWords } from "./app-tasks";
import { serviceNames } from "./app-services";

export type Category = keyof typeof serviceNames;
export type Service = { id: string; name: string; category: Category };

export const categories = Object.keys(serviceNames) as Category[];
export const categoryNames: Record<Category, string> = {
  automation: "Automation",
  coding: "Coding",
  "data-analytics": "Data and analytics",
  design: "Design",
  documents: "Documents",
  productivity: "Productivity",
  research: "Research",
  other: "Other",
};

const normalize = (text: string) => text.normalize("NFKC").toLowerCase();
const collator = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
export const services: Service[] = categories
  .flatMap((category) =>
    serviceNames[category].map((name) => ({
      id: "service-" + normalize(name).replace(/[^a-z0-9]+/g, "-"),
      name,
      category,
    })),
  )
  .sort((a, b) => collator.compare(a.name, b.name));

// Keep old links and name searches working without treating these as current
// providers or letting an unavailable name acquire a setup by coincidence.
export const manualServices: Service[] = [
  { id: "service-excalidraw", name: "Excalidraw", category: "design" },
  { id: "service-heyreach", name: "HeyReach", category: "automation" },
];
export const serviceById = new Map([...services, ...manualServices].map((s) => [s.id, s]));
export const serviceByName = new Map(services.map((s) => [s.name, s]));

export function serviceLink(item: Pick<Service, "id">, setup = "all") {
  const query = new URLSearchParams({ view: "apps", app: item.id });
  if (setup !== "all") query.set("setup", setup);
  return "/market?" + query;
}

// Search hints only. Never infer a region, a program or a destination from them.
export function variantLabel(name: string) {
  switch (name) {
    case "Customer.io":
      return t("Outside the EU");
    case "Customer.io EU":
    case "Datadog EU":
      return t("European Union");
    case "Datadog":
      return t("US1 region");
    case "Paper":
      return t("Desktop app");
    case "Paper Cloud":
      return t("Cloud app");
  }
}

const aliases = new Map<string, string>([
  ["Customer.io", "customerio कस्टमर कस्टमर.आईओ outside बाहर"],
  ["Customer.io EU", "customerio कस्टमर कस्टमर.आईओ europe european union ईयू यूरोप यूरोपीय संघ"],
  ["Datadog", "us1 डेटाडॉग यूएस1"],
  ["Datadog EU", "europe european union ईयू यूरोप यूरोपीय संघ डेटाडॉग"],
  ["Paper", "desktop local पेपर डेस्कटॉप स्थानीय"],
  ["Paper Cloud", "पेपर क्लाउड"],
  ["Monid", "मोनिड"],
  ["Plugent", "प्लगेंट प्लजेंट"],
] satisfies [(typeof serviceNames)[Category][number], string][]);

export function serviceWords(name: string) {
  const alias = aliases.get(name);
  return alias ? taskWords(name) + " " + alias : taskWords(name);
}

// "EU" alone must never match the outside-EU label.
export function serviceQuery(query: string) {
  return normalize(query)
    .trim()
    .replace(/outside (?:the )?eu|non[- ]eu|यूरोपीय संघ से बाहर/gu, "outside");
}

export function searchServices(
  query: string,
  category: Category | "all",
  guides?: ReadonlyMap<string, AppGuide>,
  showManual = false,
) {
  const term = serviceQuery(query);
  const words = term ? term.split(/\s+/) : [];
  const labels = new Map(
    categories.map((c) => [c, normalize(categoryNames[c] + " " + t(categoryNames[c]) + " " + c)]),
  );
  const direct: Service[] = [];
  const related: Service[] = [];
  for (const item of manualServices) {
    if (category !== "all" && category !== item.category) continue;
    if (term ? normalize(item.name).includes(term) : showManual) related.push(item);
  }
  for (const item of services) {
    if (category !== "all" && category !== item.category) continue;
    const name = normalize(item.name);
    if (term && name.startsWith(term)) {
      direct.push(item);
      continue;
    }
    const guide = guides?.get(item.name);
    const haystack = [name, labels.get(item.category), normalize(serviceWords(item.name))].join(" ");
    if (words.every((word) => haystack.includes(word)) || (guide && matchesApp(guide, term))) {
      related.push(item);
    }
  }
  return direct.concat(related);
}

export function taskSuggestion(category: Category) {
  switch (category) {
    case "automation":
      return t("Map the steps in a recurring task and mark where someone should review the result.");
    case "coding":
      return t("Make a checklist for reviewing a proposed code change.");
    case "data-analytics":
      return t("Outline how to compare two periods and explain what the numbers can tell us.");
    case "design":
      return t("Review a design brief and suggest three questions to ask before making a mockup.");
    case "documents":
      return t("Outline a handover document from the notes I provide.");
    case "productivity":
      return t("Turn my notes into a short list of priorities and questions for the team.");
    case "research":
      return t("Plan a source check for a claim and list the evidence we would need.");
    case "other":
      return t("Help me define the outcome I want and the information I need to get started.");
  }
}
