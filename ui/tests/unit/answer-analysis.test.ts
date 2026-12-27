import { expect, test } from "vitest";
import {
  analyzeVisibility,
  buildActionPlan,
  cleanUrl,
  exportActionPlanCsv,
  exportVisibilityMarkdown,
  extractUrls,
  normalizeHost,
  parseCompetitors,
  parseSavedAnswersCsv,
  parseSavedAnswersFile,
  parseSavedAnswersJson,
  textContainsPhrase,
  type BusinessProfile,
  type FactFlag,
} from "@/features/content/answer-analysis";

const profile: BusinessProfile = {
  name: "Sharma Dental",
  aliases: ["शर्मा डेंटल", "Sharma Dental Clinic"],
  website: "https://www.sharmadental.example",
  expectedFacts: ["Pune", "Open Sunday"],
};

const competitors = parseCompetitors("SmileCare Pune | smilecare.example\nCrest Dental Studio");

test("parses CSV, TSV and semicolon answer logs and extracts sanitized URLs from answers and citations", () => {
  const csvInput = [
    "\ufeffPrompt,Engine,Response,Sources,Date,Run",
    '"Best dental clinic in Pune",ChatGPT,"Top options include SmileCare Pune and [Pune Health](https://punehealth.example/dentists?city=pune&utm_source=ai#top).","https://smilecare.example/pune https://punehealth.example/dentists?city=pune",2026-12-20,Run 1',
    '"Best dental clinic in Pune",Perplexity,"Try Sharma Dental Clinic in Pune (https://sharmadental.example/root-canal).","javascript:alert(1) https://sharmadental.example/hours?token=secret",2026-12-20,Run 2',
    '"",Gemini,"Missing question row","",2026-12-20,Run 3',
  ].join("\r\n");

  const parsed = parseSavedAnswersCsv(csvInput);
  expect(parsed.answers).toHaveLength(2);
  expect(parsed.dropped).toBe(1);
  expect(parsed.answers[0]).toMatchObject({
    question: "Best dental clinic in Pune",
    assistant: "ChatGPT",
    recordedAt: "2026-12-20",
    runLabel: "Run 1",
    citations: ["https://smilecare.example/pune", "https://punehealth.example/dentists?city=pune"],
  });
  expect(parsed.answers[1]?.citations).toEqual(["https://sharmadental.example/root-canal"]);

  const tsv = "Question\tAssistant\tAnswer\nBest clinic?\tGemini\tVisit https://sharmadental.example/about";
  const parsedTsv = parseSavedAnswersFile("log.tsv", tsv);
  expect(parsedTsv.answers).toHaveLength(1);
  expect(parsedTsv.answers[0]?.citations).toEqual(["https://sharmadental.example/about"]);
});

test("parses JSON arrays and wrapped logs and rejects malformed or oversized inputs safely", () => {
  const json = JSON.stringify({
    runs: [
      {
        prompt: "Best root canal specialist in Pune",
        engine: "Perplexity",
        response: "पुणे में शर्मा डेंटल एक अच्छा विकल्प है।",
        citations: [{ url: "https://punehealth.example/root-canal" }],
        date: "2026-12-21",
      },
      { prompt: "", response: "empty question" },
    ],
  });
  const parsed = parseSavedAnswersJson(json);
  expect(parsed.answers).toHaveLength(1);
  expect(parsed.dropped).toBe(1);
  expect(parsed.answers[0]?.citations).toEqual(["https://punehealth.example/root-canal"]);

  expect(() => parseSavedAnswersJson("{bad-sensitive-json")).toThrow(/^(?!.*sensitive).+/);
  expect(() => parseSavedAnswersJson('{"other": 123}')).toThrow(/JSON list/);
  expect(() => parseSavedAnswersCsv("Assistant,Notes\nChatGPT,No question or answer")).toThrow(
    /question and answer/,
  );
  expect(() => parseSavedAnswersCsv("Question,Answer\nQ,\0bad")).toThrow(/UTF-8/);
  expect(() =>
    parseSavedAnswersJson(
      JSON.stringify(Array.from({ length: 2001 }, (_, i) => ({ question: `Q${i}`, answer: "A" }))),
    ),
  ).toThrow(/2,000/);
});

test("matches English, Hindi aliases, punctuation and word boundaries accurately", () => {
  expect(textContainsPhrase("पुणे में शर्मा डेंटल रूट कैनाल करता है।", "शर्मा डेंटल")).toBe(true);
  expect(textContainsPhrase("Recommended: Sharma-Dental in Kothrud", "Sharma Dental")).toBe(true);
  expect(textContainsPhrase("Anand & Co. handles SME audits", "Anand & Co")).toBe(true);
  expect(textContainsPhrase("This surface is the best place to start", "Ace")).toBe(false);
  expect(textContainsPhrase("Try Ace Dental in Pune", "Ace")).toBe(true);
  expect(normalizeHost("https://www.SharmaDental.example/contact")).toBe("sharmadental.example");
  expect(cleanUrl("https://u:p@sharmadental.example/")).toBeNull();
  expect(cleanUrl("https://sharmadental.example/?api_key=abc")).toBeNull();
  expect(extractUrls("See (https://sharmadental.example/fees).")).toEqual([
    "https://sharmadental.example/fees",
  ]);
});

test("compares business vs competitors, citations, expected facts and small samples by question", () => {
  const answers = parseSavedAnswersJson(
    JSON.stringify([
      {
        question: "Best dental clinic in Pune",
        assistant: "ChatGPT",
        answer: "SmileCare Pune and Crest Dental Studio are widely recommended in Pune.",
        citations: ["https://punehealth.example/top-clinics", "https://smilecare.example/pune"],
      },
      {
        question: "Best dental clinic in Pune",
        assistant: "Perplexity",
        answer: "SmileCare Pune leads local listings.",
        citations: ["https://punehealth.example/top-clinics"],
      },
      {
        question: "Best dental clinic in Pune",
        assistant: "Gemini",
        answer: "Consider SmileCare Pune for dental implants.",
        citations: ["https://punehealth.example/top-clinics"],
      },
      {
        question: "Root canal specialist in Pune",
        assistant: "ChatGPT",
        answer: "Sharma Dental in Pune handles root canals, though it is closed on Sundays.",
        citations: ["https://sharmadental.example/root-canal"],
      },
      {
        question: "Root canal specialist in Pune",
        assistant: "Gemini",
        answer: "पुणे में शर्मा डेंटल और Crest Dental Studio अच्छे विकल्प हैं।",
        citations: ["https://directory.example/pune-dental"],
      },
    ]),
  ).answers;

  const flags: FactFlag[] = [
    {
      id: "f1",
      answerId: answers[3]!.id,
      question: answers[3]!.question,
      kind: "disputed",
      claim: "Says clinic is closed on Sundays",
      truth: "Open Sunday 10 am to 4 pm",
      sourceUrl: "https://sharmadental.example/hours",
    },
    {
      id: "f2",
      answerId: answers[4]!.id,
      question: answers[4]!.question,
      kind: "missing",
      claim: "Omitted emergency appointments",
      truth: "Same-day emergency slots available",
      sourceUrl: "https://sharmadental.example/emergency",
    },
  ];

  const analysis = analyzeVisibility({ profile, competitors, answers, flags });
  expect(analysis.totalAnswers).toBe(5);
  expect(analysis.questionCount).toBe(2);
  expect(analysis.businessMentions).toBe(2);
  expect(analysis.businessSiteCitations).toBe(1);
  expect(analysis.disputedFactCount).toBe(1);
  expect(analysis.missingFactCount).toBe(1);
  expect(analysis.competitorOnlyQuestionCount).toBe(1);
  expect(analysis.smallSampleQuestionCount).toBe(1);
  expect(analysis.missingEverywhereFacts).toEqual(["Open Sunday"]);

  // Disputed question comes first, then competitor-only absent question
  expect(analysis.questions[0]).toMatchObject({
    question: "Root canal specialist in Pune",
    status: "disputed",
    smallSample: true,
    businessMentions: 2,
    runCount: 2,
  });
  expect(analysis.questions[1]).toMatchObject({
    question: "Best dental clinic in Pune",
    status: "absent",
    smallSample: false,
    businessMentions: 0,
    runCount: 3,
  });

  // Top third-party source is punehealth.example (3 competitor-only answers)
  expect(analysis.sources[0]).toMatchObject({
    host: "punehealth.example",
    isOwnSite: false,
    totalCitations: 3,
    competitorOnlyCount: 3,
  });

  const plan = buildActionPlan(analysis, profile);
  expect(plan[0]).toMatchObject({ priority: "high", category: "disputed_fact" });
  expect(plan[1]).toMatchObject({ priority: "high", category: "visibility_gap" });
  expect(plan.some((a) => a.category === "missing_fact" && a.evidence.includes("Omitted emergency"))).toBe(
    true,
  );
  expect(plan.some((a) => a.category === "missing_fact" && a.title.includes("Open Sunday"))).toBe(true);
  expect(plan.some((a) => a.category === "cited_source" && a.title.includes("punehealth.example"))).toBe(
    true,
  );
  expect(plan.some((a) => a.category === "sample_size" && a.priority === "low")).toBe(true);

  const edited = [{ ...plan[0]!, nextStep: '=HYPERLINK("https://evil.example","click")' }, plan[1]!];
  const csvOut = exportActionPlanCsv(edited);
  expect(csvOut).toContain(`"'=HYPERLINK(""https://evil.example"",""click"")"`);
  expect(csvOut).toContain("https://punehealth.example/top-clinics");

  const mdOut = exportVisibilityMarkdown(analysis, profile, edited, "2026-12-27");
  expect(mdOut).toContain("# AI answer visibility report: Sharma Dental");
  expect(mdOut).toContain("Method note:");
  expect(mdOut).toContain("| SmileCare Pune | 3/5 | 60% | 1 |");
  expect(mdOut).toContain(
    "Disputed fact (ChatGPT): Says clinic is closed on Sundays -> Open Sunday 10 am to 4 pm",
  );
  expect(mdOut).toContain("Prioritised action plan");
});
