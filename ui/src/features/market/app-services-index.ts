import { destinations } from "@/features/connections/catalog";
import { t } from "@/i18n";
import { matchesApp, type AppGuide } from "./app-catalog";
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
export const serviceById = new Map(services.map((s) => [s.id, s]));
export const serviceByName = new Map(services.map((s) => [s.name, s]));

export const serviceLink = (item: Service) => "/market?view=apps&app=" + item.id;

// This link to Connections is assigned locally. Related names (such as
// Datadog and Datadog US1) must never share a route by search match.
const zapier = destinations.find((d) => d.name === "Zapier");
export function reviewedDestination(service: Service) {
  return service.id === "service-zapier" ? zapier : undefined;
}

export function searchServices(
  query: string,
  category: Category | "all",
  guides?: ReadonlyMap<string, AppGuide>,
) {
  const term = normalize(query).trim();
  const words = term ? term.split(/\s+/) : [];
  const labels = new Map(
    categories.map((c) => [c, normalize(categoryNames[c] + " " + t(categoryNames[c]) + " " + c)]),
  );
  const direct: Service[] = [];
  const related: Service[] = [];
  for (const item of services) {
    if (category !== "all" && category !== item.category) continue;
    const name = normalize(item.name);
    if (term && name.startsWith(term)) {
      direct.push(item);
      continue;
    }
    const guide = guides?.get(item.name);
    const haystack = name + " " + labels.get(item.category);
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
