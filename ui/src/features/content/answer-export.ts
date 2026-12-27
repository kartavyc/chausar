import { t, tn } from "@/i18n";
import { csv } from "@/kit/view/cells";
import type { BusinessProfile } from "./answer-import";
import type { VisibilityAnalysis } from "./answer-analysis";

export type ActionPriority = "high" | "medium" | "low";

export type ActionCategory =
  "disputed_fact" | "visibility_gap" | "missing_fact" | "cited_source" | "sample_size" | "custom";

export type SuggestedAction = {
  id: string;
  priority: ActionPriority;
  category: ActionCategory;
  question: string;
  title: string;
  nextStep: string;
  targetUrl: string;
  evidence: string;
  mentionSummary: string;
  competitorsNamed: string[];
  citedUrls: string[];
  answerIds: string[];
};

const priorityRank: Record<ActionPriority, number> = { high: 0, medium: 1, low: 2 };

function shorten(text: string, max = 85) {
  return text.length > max ? text.slice(0, max - 1).trimEnd() + "…" : text;
}

export function buildActionPlan(analysis: VisibilityAnalysis, profile: BusinessProfile): SuggestedAction[] {
  const actions: SuggestedAction[] = [];

  for (const q of analysis.questions) {
    for (const ans of q.answers) {
      for (const flag of ans.flags) {
        if (flag.kind !== "disputed") continue;
        actions.push({
          id: `disputed:${flag.id}`,
          priority: "high",
          category: "disputed_fact",
          question: q.question,
          title: t("Correct disputed fact: {claim}", { claim: shorten(flag.claim, 72) }),
          nextStep: t(
            "Update your website and public listings to state: {truth}. Then use the feedback option in {assistant} to report the mistake.",
            { truth: flag.truth, assistant: ans.assistant },
          ),
          targetUrl: flag.sourceUrl || profile.website,
          evidence: t("{assistant} on {question}: stated {claim}. Verified fact: {truth}.", {
            assistant: ans.assistant,
            question: q.question,
            claim: flag.claim,
            truth: flag.truth,
          }),
          mentionSummary: t("{mentions} of {runs} runs", {
            mentions: q.businessMentions,
            runs: q.runCount,
          }),
          competitorsNamed: ans.competitorsNamed,
          citedUrls: ans.citations,
          answerIds: [ans.id],
        });
      }
    }
  }

  for (const q of analysis.questions) {
    if (q.businessMentions > 0 || !q.competitorCounts.length) continue;
    const rivals = q.competitorCounts.map((c) => `${c.name} (${c.count}/${q.runCount})`);
    const topUrls = q.citations.filter((c) => !c.isOwnSite).slice(0, 4);
    const hosts = [...new Set(topUrls.map((c) => c.host))];
    actions.push({
      id: `gap:${q.key}`,
      priority: "high",
      category: "visibility_gap",
      question: q.question,
      title: t("Build coverage for {question}", { question: shorten(q.question, 72) }),
      nextStep: hosts.length
        ? t(
            "Publish a direct page answering this question on your site, and check whether your business details are accurate on {hosts}.",
            { hosts: hosts.join(", ") },
          )
        : t(
            "Publish a clear page answering this question on your website and confirm your core listings match.",
          ),
      targetUrl: topUrls[0]?.url || profile.website,
      evidence: t("Named in 0 of {runs} saved runs. Competitors named instead: {competitors}.", {
        runs: q.runCount,
        competitors: rivals.join(", "),
      }),
      mentionSummary: t("0 of {runs} runs", { runs: q.runCount }),
      competitorsNamed: q.competitorCounts.map((c) => c.name),
      citedUrls: topUrls.map((c) => c.url),
      answerIds: q.answers.map((a) => a.id),
    });
  }

  for (const q of analysis.questions) {
    for (const ans of q.answers) {
      for (const flag of ans.flags) {
        if (flag.kind !== "missing") continue;
        actions.push({
          id: `missing:${flag.id}`,
          priority: "medium",
          category: "missing_fact",
          question: q.question,
          title: t("Add missing fact: {claim}", { claim: shorten(flag.claim, 72) }),
          nextStep: t(
            "State {truth} prominently on your service page and public profiles so assistants can pick it up.",
            { truth: flag.truth },
          ),
          targetUrl: flag.sourceUrl || profile.website,
          evidence: t("Flagged in {assistant} on {question}: omitted {claim}.", {
            assistant: ans.assistant,
            question: q.question,
            claim: flag.claim,
          }),
          mentionSummary: t("{mentions} of {runs} runs", {
            mentions: q.businessMentions,
            runs: q.runCount,
          }),
          competitorsNamed: ans.competitorsNamed,
          citedUrls: ans.citations,
          answerIds: [ans.id],
        });
      }
    }
  }

  for (const fact of analysis.missingEverywhereFacts) {
    const businessAnswers = analysis.questions.flatMap((q) => q.answers).filter((a) => a.businessMentioned);
    actions.push({
      id: `expected:${fact.toLowerCase().normalize("NFC")}`,
      priority: "medium",
      category: "missing_fact",
      question: t("All questions mentioning {business}", { business: profile.name }),
      title: t("Clarify {fact} on your public pages", { fact: shorten(fact, 72) }),
      nextStep: t(
        "Add {fact} in plain text on your homepage, relevant service pages and business profiles.",
        {
          fact,
        },
      ),
      evidence: tn(
        businessAnswers.length,
        "Not mentioned in the 1 saved answer that named {business}.",
        "Not mentioned in any of the {n} saved answers that named {business}.",
        { business: profile.name },
      ),
      targetUrl: profile.website,
      mentionSummary: t("{mentions} of {runs} runs", {
        mentions: analysis.businessMentions,
        runs: analysis.totalAnswers,
      }),
      competitorsNamed: [],
      citedUrls: [],
      answerIds: businessAnswers.map((a) => a.id),
    });
  }

  const thirdParty = analysis.sources.filter((s) => !s.isOwnSite && s.competitorOnlyCount > 0).slice(0, 5);
  for (const source of thirdParty) {
    const sampleUrls = source.urls.slice(0, 3).map((u) => u.url);
    actions.push({
      id: `source:${source.host}`,
      priority: "medium",
      category: "cited_source",
      question: source.urls[0]?.questions[0] ?? t("Multiple questions"),
      title: t("Review third-party source: {host}", { host: source.host }),
      nextStep: t(
        "Check if {business} can maintain an accurate profile or earn genuine coverage on {host}, and keep name, address and services consistent.",
        { business: profile.name, host: source.host },
      ),
      targetUrl: sampleUrls[0] ?? `https://${source.host}`,
      evidence: tn(
        source.competitorOnlyCount,
        "Cited in 1 saved answer where competitors appeared without {business}.",
        "Cited in {n} saved answers where competitors appeared without {business}.",
        { business: profile.name },
      ),
      mentionSummary: tn(source.questionCount, "1 question", "{n} questions"),
      competitorsNamed: [],
      citedUrls: sampleUrls,
      answerIds: [],
    });
  }

  const small = analysis.questions.filter((q) => q.smallSample);
  if (small.length > 0) {
    const preview = small
      .slice(0, 3)
      .map((q) => `"${shorten(q.question, 50)}" (${q.runCount})`)
      .join(", ");
    actions.push({
      id: "sample:small",
      priority: "low",
      category: "sample_size",
      question:
        small.length === 1
          ? small[0]!.question
          : t("{n} questions with fewer than 3 runs", { n: small.length }),
      title: t("Collect at least 3 runs per question"),
      nextStep: t(
        "Run each priority question 3 to 5 times in clean sessions across assistants and import the saved answers to check stability.",
      ),
      targetUrl: "",
      evidence:
        small.length > 3
          ? t("Small sample on {preview} and {more} more. AI recommendations vary run to run.", {
              preview,
              more: small.length - 3,
            })
          : t("Small sample on {preview}. AI recommendations vary run to run.", { preview }),
      mentionSummary: tn(small.length, "1 small sample", "{n} small samples"),
      competitorsNamed: [],
      citedUrls: [],
      answerIds: small.flatMap((q) => q.answers.map((a) => a.id)),
    });
  }

  return actions.sort(
    (a, b) => priorityRank[a.priority] - priorityRank[b.priority] || a.id.localeCompare(b.id),
  );
}

export const priorityWord: Record<ActionPriority, string> = {
  high: "High",
  medium: "Medium",
  low: "Low",
};

export const categoryWord: Record<ActionCategory, string> = {
  disputed_fact: "Disputed fact",
  visibility_gap: "Visibility gap",
  missing_fact: "Missing fact",
  cited_source: "Cited source",
  sample_size: "Sample check",
  custom: "Custom",
};

export function exportActionPlanCsv(items: SuggestedAction[]): string {
  return csv(
    [
      t("Priority"),
      t("Category"),
      t("Question"),
      t("Action"),
      t("Next step"),
      t("Page or listing"),
      t("Business mentions"),
      t("Competitors named"),
      t("Cited sources"),
      t("Evidence"),
    ],
    items.map((item) => [
      t(priorityWord[item.priority]),
      t(categoryWord[item.category]),
      item.question,
      item.title.trim(),
      item.nextStep.trim(),
      item.targetUrl.trim(),
      item.mentionSummary,
      item.competitorsNamed.join(", "),
      item.citedUrls.join(" "),
      item.evidence,
    ]),
  );
}

export function exportVisibilityMarkdown(
  analysis: VisibilityAnalysis,
  profile: BusinessProfile,
  selectedActions: SuggestedAction[],
  exportedOn = new Date().toISOString().slice(0, 10),
): string {
  const pct = (rate: number) => `${Math.round(rate * 100)}%`;
  const lines: string[] = [
    `# ${t("AI answer visibility report")}: ${profile.name}`,
    "",
    `- ${t("Date")}: ${exportedOn}`,
    ...(profile.website ? [`- ${t("Website")}: ${profile.website}`] : []),
    ...(profile.aliases.length ? [`- ${t("Alternate names")}: ${profile.aliases.join(", ")}`] : []),
    `- ${t("Saved answers reviewed")}: ${analysis.totalAnswers} (${analysis.questionCount} ${t("questions")})`,
    `- ${t("Business mentions")}: ${analysis.businessMentions} / ${analysis.totalAnswers} (${pct(analysis.businessMentionRate)})`,
    `- ${t("Own website cited")}: ${analysis.businessSiteCitations} / ${analysis.totalAnswers}`,
    `- ${t("Flagged facts")}: ${analysis.disputedFactCount} ${t("disputed")}, ${analysis.missingFactCount} ${t("missing")}`,
    "",
    `> ${t("Method note: These findings come only from the saved AI answers imported on this device. AI recommendations vary from run to run and do not guarantee future placement.")}`,
    "",
  ];

  if (analysis.competitors.length) {
    lines.push(`## ${t("Competitor comparison")}`, "");
    lines.push(`| ${t("Business")} | ${t("Mentions")} | ${t("Share")} | ${t("Own site cited")} |`);
    lines.push("| --- | ---: | ---: | ---: |");
    lines.push(
      `| ${profile.name} | ${analysis.businessMentions}/${analysis.totalAnswers} | ${pct(analysis.businessMentionRate)} | ${analysis.businessSiteCitations} |`,
    );
    for (const c of analysis.competitors) {
      lines.push(
        `| ${c.name} | ${c.mentions}/${analysis.totalAnswers} | ${pct(c.rate)} | ${c.siteCitations} |`,
      );
    }
    lines.push("");
  }

  lines.push(`## ${t("Questions and citations")}`, "");
  for (const q of analysis.questions) {
    lines.push(`### ${q.question}`);
    lines.push(
      `- ${t("Business mentions")}: ${q.businessMentions}/${q.runCount}${q.smallSample ? ` (${t("Small sample")})` : ""}`,
    );
    if (q.competitorCounts.length) {
      lines.push(
        `- ${t("Competitors named")}: ${q.competitorCounts.map((c) => `${c.name} (${c.count}/${q.runCount})`).join(", ")}`,
      );
    }
    if (q.citations.length) {
      lines.push(`- ${t("Cited sources")}: ${q.citations.map((c) => `${c.url} (${c.count})`).join(", ")}`);
    }
    for (const a of q.answers) {
      for (const f of a.flags) {
        lines.push(
          `- ${f.kind === "disputed" ? t("Disputed fact") : t("Missing fact")} (${a.assistant}): ${f.claim} -> ${f.truth}${f.sourceUrl ? ` (${f.sourceUrl})` : ""}`,
        );
      }
    }
    lines.push("");
  }

  lines.push(`## ${t("Prioritised action plan")}`, "");
  if (!selectedActions.length) {
    lines.push(t("No actions selected."));
  } else {
    selectedActions.forEach((item, index) => {
      lines.push(`${index + 1}. **[${t(priorityWord[item.priority])}] ${item.title.trim()}**`);
      if (item.question) lines.push(`   - ${t("Question")}: ${item.question}`);
      if (item.nextStep.trim()) lines.push(`   - ${t("Next step")}: ${item.nextStep.trim()}`);
      if (item.targetUrl.trim()) lines.push(`   - ${t("Page or listing")}: ${item.targetUrl.trim()}`);
      lines.push(`   - ${t("Evidence")}: ${item.evidence}`);
      if (item.citedUrls.length) lines.push(`   - ${t("Cited sources")}: ${item.citedUrls.join(", ")}`);
    });
  }
  lines.push("");
  return lines.join("\n");
}
