import {
  normalizeHost,
  type BusinessProfile,
  type Competitor,
  type FactFlag,
  type SavedAnswer,
} from "./answer-import";

export * from "./answer-import";
export * from "./answer-export";

export type EvaluatedAnswer = SavedAnswer & {
  businessNamed: boolean;
  businessCited: boolean;
  businessMentioned: boolean;
  competitorsNamed: string[];
  competitorsCited: string[];
  missingExpectedFacts: string[];
  flags: FactFlag[];
};

export type QuestionCitation = {
  url: string;
  host: string;
  count: number;
  isOwnSite: boolean;
  inBusinessAnswers: number;
  inCompetitorOnlyAnswers: number;
};

export type QuestionStatus = "disputed" | "absent" | "unmentioned" | "partial" | "visible";

export type QuestionSummary = {
  key: string;
  question: string;
  answers: EvaluatedAnswer[];
  runCount: number;
  smallSample: boolean;
  businessMentions: number;
  businessNamedCount: number;
  businessSiteCitations: number;
  competitorCounts: { id: string; name: string; count: number }[];
  citations: QuestionCitation[];
  flagCount: number;
  disputedCount: number;
  missingCount: number;
  status: QuestionStatus;
};

export type SourceSummary = {
  host: string;
  isOwnSite: boolean;
  totalCitations: number;
  questionCount: number;
  businessAnswerCount: number;
  competitorOnlyCount: number;
  urls: { url: string; count: number; questions: string[] }[];
};

export type AssistantSummary = {
  assistant: string;
  total: number;
  businessMentions: number;
  rate: number;
};

export type CompetitorSummary = {
  id: string;
  name: string;
  mentions: number;
  siteCitations: number;
  rate: number;
  questionsWhereAhead: number;
};

export type VisibilityAnalysis = {
  ownHost: string;
  totalAnswers: number;
  questionCount: number;
  businessMentions: number;
  businessNamedCount: number;
  businessSiteCitations: number;
  businessMentionRate: number;
  disputedFactCount: number;
  missingFactCount: number;
  smallSampleQuestionCount: number;
  competitorOnlyQuestionCount: number;
  assistants: AssistantSummary[];
  competitors: CompetitorSummary[];
  questions: QuestionSummary[];
  sources: SourceSummary[];
  missingEverywhereFacts: string[];
};

function escapeRegex(text: string) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Unicode-aware phrase matcher that works for English, Hindi (Devanagari) and mixed punctuation. */
export function textContainsPhrase(haystack: string, needle: string): boolean {
  const phrase = needle.trim().normalize("NFC").toLowerCase();
  if (!phrase || phrase.length < 2) return false;
  const text = haystack.normalize("NFC").toLowerCase();
  const tokens = phrase
    .split(/[\s\-–—_/]+/)
    .filter(Boolean)
    .map(escapeRegex);
  if (!tokens.length) return false;
  const core = tokens.join("[\\s\\-–—_/]+");
  const startWord = /^[\p{L}\p{M}\p{N}]/u.test(phrase);
  const endWord = /[\p{L}\p{M}\p{N}]$/u.test(phrase);
  const pattern = `${startWord ? "(?<![\\p{L}\\p{M}\\p{N}])" : ""}${core}${
    endWord ? "(?![\\p{L}\\p{M}\\p{N}])" : ""
  }`;
  try {
    return new RegExp(pattern, "u").test(text);
  } catch {
    return text.includes(phrase);
  }
}

function hostMatches(candidateHost: string, ownHost: string) {
  if (!candidateHost || !ownHost) return false;
  return candidateHost === ownHost || candidateHost.endsWith("." + ownHost);
}

const statusOrder: Record<QuestionStatus, number> = {
  disputed: 0,
  absent: 1,
  unmentioned: 2,
  partial: 3,
  visible: 4,
};

export function analyzeVisibility(input: {
  profile: BusinessProfile;
  competitors: Competitor[];
  answers: SavedAnswer[];
  flags: FactFlag[];
}): VisibilityAnalysis {
  const { profile, competitors, answers, flags } = input;
  const ownHost = normalizeHost(profile.website);
  const businessNames = [profile.name, ...profile.aliases].map((s) => s.trim()).filter(Boolean);
  const flagsByAnswer = new Map<string, FactFlag[]>();
  for (const flag of flags) {
    const list = flagsByAnswer.get(flag.answerId) ?? [];
    list.push(flag);
    flagsByAnswer.set(flag.answerId, list);
  }

  const assistantMap = new Map<string, { total: number; businessMentions: number }>();
  const competitorTotals = new Map<string, { mentions: number; siteCitations: number; ahead: Set<string> }>();
  for (const comp of competitors)
    competitorTotals.set(comp.id, { mentions: 0, siteCitations: 0, ahead: new Set() });

  const questionGroups = new Map<string, { question: string; answers: EvaluatedAnswer[] }>();
  const sourceMap = new Map<
    string,
    {
      isOwnSite: boolean;
      totalCitations: number;
      questions: Set<string>;
      businessAnswerCount: number;
      competitorOnlyCount: number;
      urls: Map<string, { count: number; questions: Set<string> }>;
    }
  >();

  let businessMentions = 0;
  let businessNamedCount = 0;
  let businessSiteCitations = 0;
  let disputedFactCount = 0;
  let missingFactCount = 0;

  const factSeenInBusinessAnswers = new Map<string, boolean>();
  for (const fact of profile.expectedFacts) factSeenInBusinessAnswers.set(fact, false);

  for (const ans of answers) {
    const citedHosts = ans.citations.map((u) => normalizeHost(u)).filter(Boolean);
    const businessNamed = businessNames.some((name) => textContainsPhrase(ans.answer, name));
    const businessCited = ownHost ? citedHosts.some((host) => hostMatches(host, ownHost)) : false;
    const businessMentioned = businessNamed || businessCited;

    if (businessMentioned) businessMentions++;
    if (businessNamed) businessNamedCount++;
    if (businessCited) businessSiteCitations++;

    const competitorsNamed: string[] = [];
    const competitorsCited: string[] = [];
    for (const comp of competitors) {
      const names = [comp.name, ...comp.aliases].filter(Boolean);
      const named = names.some((n) => textContainsPhrase(ans.answer, n));
      const cited = comp.website ? citedHosts.some((h) => hostMatches(h, comp.website)) : false;
      if (named || cited) {
        competitorsNamed.push(comp.name);
        if (cited) competitorsCited.push(comp.name);
        const stat = competitorTotals.get(comp.id)!;
        stat.mentions++;
        if (cited) stat.siteCitations++;
      }
    }

    const missingExpectedFacts: string[] = [];
    if (businessMentioned) {
      for (const fact of profile.expectedFacts) {
        if (textContainsPhrase(ans.answer, fact)) factSeenInBusinessAnswers.set(fact, true);
        else missingExpectedFacts.push(fact);
      }
    }

    const ansFlags = flagsByAnswer.get(ans.id) ?? [];
    for (const f of ansFlags) {
      if (f.kind === "disputed") disputedFactCount++;
      else missingFactCount++;
    }

    const evaluated: EvaluatedAnswer = {
      ...ans,
      businessNamed,
      businessCited,
      businessMentioned,
      competitorsNamed,
      competitorsCited,
      missingExpectedFacts,
      flags: ansFlags,
    };

    const qKey = ans.question.trim().replace(/\s+/g, " ").toLowerCase().normalize("NFC");
    const group = questionGroups.get(qKey) ?? { question: ans.question.trim(), answers: [] };
    group.answers.push(evaluated);
    questionGroups.set(qKey, group);

    const aStat = assistantMap.get(ans.assistant) ?? { total: 0, businessMentions: 0 };
    aStat.total++;
    if (businessMentioned) aStat.businessMentions++;
    assistantMap.set(ans.assistant, aStat);

    const competitorOnly = !businessMentioned && competitorsNamed.length > 0;
    const seenHostsInAnswer = new Set<string>();
    for (const url of ans.citations) {
      const host = normalizeHost(url);
      if (!host) continue;
      const isOwnSite = hostMatches(host, ownHost);
      const entry = sourceMap.get(host) ?? {
        isOwnSite,
        totalCitations: 0,
        questions: new Set(),
        businessAnswerCount: 0,
        competitorOnlyCount: 0,
        urls: new Map(),
      };
      entry.totalCitations++;
      entry.questions.add(group.question);
      if (!seenHostsInAnswer.has(host)) {
        seenHostsInAnswer.add(host);
        if (businessMentioned) entry.businessAnswerCount++;
        if (competitorOnly) entry.competitorOnlyCount++;
      }
      const urlStat = entry.urls.get(url) ?? { count: 0, questions: new Set() };
      urlStat.count++;
      urlStat.questions.add(group.question);
      entry.urls.set(url, urlStat);
      sourceMap.set(host, entry);
    }
  }

  const questions: QuestionSummary[] = [];
  for (const [key, group] of questionGroups) {
    const runCount = group.answers.length;
    const qBusinessMentions = group.answers.filter((a) => a.businessMentioned).length;
    const qBusinessNamed = group.answers.filter((a) => a.businessNamed).length;
    const qBusinessCited = group.answers.filter((a) => a.businessCited).length;
    const compCounts = competitors
      .map((comp) => {
        const count = group.answers.filter((a) => a.competitorsNamed.includes(comp.name)).length;
        if (count > qBusinessMentions) competitorTotals.get(comp.id)!.ahead.add(key);
        return { id: comp.id, name: comp.name, count };
      })
      .filter((c) => c.count > 0)
      .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));

    const citeMap = new Map<string, QuestionCitation>();
    for (const a of group.answers) {
      const compOnly = !a.businessMentioned && a.competitorsNamed.length > 0;
      for (const url of a.citations) {
        const host = normalizeHost(url);
        const existing = citeMap.get(url) ?? {
          url,
          host,
          count: 0,
          isOwnSite: hostMatches(host, ownHost),
          inBusinessAnswers: 0,
          inCompetitorOnlyAnswers: 0,
        };
        existing.count++;
        if (a.businessMentioned) existing.inBusinessAnswers++;
        if (compOnly) existing.inCompetitorOnlyAnswers++;
        citeMap.set(url, existing);
      }
    }
    const citations = [...citeMap.values()].sort(
      (a, b) =>
        b.inCompetitorOnlyAnswers - a.inCompetitorOnlyAnswers ||
        b.count - a.count ||
        a.url.localeCompare(b.url),
    );
    const disputedCount = group.answers.reduce(
      (sum, a) => sum + a.flags.filter((f) => f.kind === "disputed").length,
      0,
    );
    const missingCount = group.answers.reduce(
      (sum, a) => sum + a.flags.filter((f) => f.kind === "missing").length,
      0,
    );
    const status: QuestionStatus =
      disputedCount > 0
        ? "disputed"
        : qBusinessMentions === 0 && compCounts.length > 0
          ? "absent"
          : qBusinessMentions === 0
            ? "unmentioned"
            : qBusinessMentions < runCount
              ? "partial"
              : "visible";

    questions.push({
      key,
      question: group.question,
      answers: group.answers,
      runCount,
      smallSample: runCount < 3,
      businessMentions: qBusinessMentions,
      businessNamedCount: qBusinessNamed,
      businessSiteCitations: qBusinessCited,
      competitorCounts: compCounts,
      citations,
      flagCount: disputedCount + missingCount,
      disputedCount,
      missingCount,
      status,
    });
  }

  questions.sort(
    (a, b) =>
      statusOrder[a.status] - statusOrder[b.status] ||
      b.runCount - a.runCount ||
      a.question.localeCompare(b.question),
  );

  const assistants: AssistantSummary[] = [...assistantMap.entries()]
    .map(([assistant, stat]) => ({
      assistant,
      total: stat.total,
      businessMentions: stat.businessMentions,
      rate: stat.total ? stat.businessMentions / stat.total : 0,
    }))
    .sort((a, b) => b.total - a.total || a.assistant.localeCompare(b.assistant));

  const competitorSummaries: CompetitorSummary[] = competitors
    .map((comp) => {
      const stat = competitorTotals.get(comp.id)!;
      return {
        id: comp.id,
        name: comp.name,
        mentions: stat.mentions,
        siteCitations: stat.siteCitations,
        rate: answers.length ? stat.mentions / answers.length : 0,
        questionsWhereAhead: stat.ahead.size,
      };
    })
    .sort((a, b) => b.mentions - a.mentions || a.name.localeCompare(b.name));

  const sources: SourceSummary[] = [...sourceMap.entries()]
    .map(([host, stat]) => ({
      host,
      isOwnSite: stat.isOwnSite,
      totalCitations: stat.totalCitations,
      questionCount: stat.questions.size,
      businessAnswerCount: stat.businessAnswerCount,
      competitorOnlyCount: stat.competitorOnlyCount,
      urls: [...stat.urls.entries()]
        .map(([url, u]) => ({ url, count: u.count, questions: [...u.questions].sort() }))
        .sort((a, b) => b.count - a.count || a.url.localeCompare(b.url)),
    }))
    .sort(
      (a, b) =>
        b.competitorOnlyCount - a.competitorOnlyCount ||
        b.totalCitations - a.totalCitations ||
        a.host.localeCompare(b.host),
    );

  const missingEverywhereFacts =
    businessMentions > 0
      ? profile.expectedFacts.filter((fact) => factSeenInBusinessAnswers.get(fact) === false)
      : [];

  return {
    ownHost,
    totalAnswers: answers.length,
    questionCount: questions.length,
    businessMentions,
    businessNamedCount,
    businessSiteCitations,
    businessMentionRate: answers.length ? businessMentions / answers.length : 0,
    disputedFactCount,
    missingFactCount,
    smallSampleQuestionCount: questions.filter((q) => q.smallSample).length,
    competitorOnlyQuestionCount: questions.filter(
      (q) => q.businessMentions === 0 && q.competitorCounts.length > 0,
    ).length,
    assistants,
    competitors: competitorSummaries,
    questions,
    sources,
    missingEverywhereFacts,
  };
}
