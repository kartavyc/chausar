import { t } from "@/i18n";

export const topics = ["figures", "day", "meeting", "status", "research"] as const;
export type Topic = (typeof topics)[number];

export function starter(topic: Topic) {
  switch (topic) {
    case "figures":
      return {
        title: t("Business figures"),
        context: t("What should I look closer at?"),
        request: t(
          "Check Money for this month so far. Show payments received, refunds and expenses separately, then the balance across all open invoices. Which overdue invoice needs attention first?",
        ),
        sections: [
          t("Payments, refunds and expenses this month"),
          t("Still owed across all open invoices"),
          t("Which invoice to follow up and why"),
        ],
      };
    case "day":
      return {
        title: t("Plan my day"),
        context: t("Any time to keep free?"),
        request: t(
          "Check today’s appointments, overdue promises and tasks due today. Put fixed times first. Flag clashes, then suggest three priorities, when to do them and what can wait.",
        ),
        sections: [
          t("Fixed times and clashes"),
          t("Promises due or overdue"),
          t("Top priorities and time to set aside"),
          t("What can wait"),
        ],
      };
    case "meeting":
      return {
        title: t("Meeting briefing"),
        context: t("Who are you meeting, when and what do you need to decide?"),
        request: t(
          "Find the matching appointment and customer. Check the last dated notes, promises and unpaid invoices for this customer only. Summarise what we agreed, what is still open and two questions to ask. If more than one customer matches, ask me first.",
        ),
        sections: [
          t("Who, when and the decision to make"),
          t("Last agreement and open promises"),
          t("Unpaid invoices for this customer"),
          t("Questions to ask"),
        ],
      };
    case "status":
      return {
        title: t("Status update"),
        context: t("Which project, who will read it and what dates should it cover?"),
        request: t(
          "Draft a short update for my review. Check the project’s tasks and dated results. Separate finished work from work in progress. List blockers, decisions needed and the next step with a name and due date where recorded. Leave out private notes.",
        ),
        sections: [
          t("Project, audience and dates"),
          t("Finished work and proof"),
          t("In progress and blocked"),
          t("Next step, who and by when"),
        ],
      };
    case "research":
      return {
        title: t("Deep research"),
        context: t("What decision are you making? Include the options, place and time period."),
        request: t(
          "Compare the options using the sources I provide and current public information you can access. Check key claims against independent original sources. Compare like units, flag disagreements and explain what would change the recommendation. If you can’t check the web, ask for links or files.",
        ),
        sections: [
          t("Decision, options and scope"),
          t("Evidence for each option and comparable figures"),
          t("Where sources disagree"),
          t("Recommendation and what could change it"),
        ],
      };
  }
}

export function workspaceDay(timeZone: string) {
  return new Intl.DateTimeFormat("en-CA", { timeZone }).format(Date.now());
}

export function requestFor(topic: Topic, day: string, zone: string) {
  const { title, request } = starter(topic);
  return [
    t("{title} for {date} ({zone})", { title, date: day, zone }),
    request,
    t(
      "Link each finding to the record or original source you checked and give its date. Quote figures with their units, currency and period. Use recorded totals, never guess. Say what’s missing and ask me for it.",
    ),
    t("Reply here only. Don’t change records, contact anyone or spend money."),
  ].join("\n\n");
}

// Saved reports are static and cannot contain live links. Keep the reference readable in exports too.
export function outlineFor(topic: Topic, day: string, amounts?: string) {
  const { title, sections } = starter(topic);
  const headings = [
    ...(topic === "figures" && amounts ? sections.slice(2) : sections),
    t("Sources, dates and figures to verify"),
    t("What is still missing"),
  ];
  const notes = headings.map((heading) => "## " + heading + "\n\n" + t("To check"));
  return {
    title: t("{title} · {date}", { title, date: day }),
    body: [amounts, ...notes].filter(Boolean).join("\n\n"),
  };
}
