import { expect } from "@playwright/test";

type Obj = { id: string };

export type Call = (op: string, input?: unknown, ws?: string) => Promise<unknown>;
type Step = "told" | "matched" | "ready";

export async function candidateRecord(call: Call, ws: string, person: string) {
  const { candidate } = (await call("careers.candidate", { id: person }, ws)) as {
    candidate: { ref: string };
  };
  const lookup = async () => {
    const found = (await call(
      "objects.query",
      { type: "candidate", where: [{ field: "label", op: "eq", value: candidate.ref }] },
      ws,
    )) as { rows: Obj[] };
    return found.rows[0]?.id;
  };
  await expect.poll(lookup).toBeTruthy();
  return { type: "candidate", id: (await lookup())! };
}

/**
 * One invented person, made through the engine's operations: up to what they told us, up to a job
 * matched for them, or up to an application waiting for their yes.
 */
export async function waiting(
  call: Call,
  ws: string,
  upTo: Step = "ready",
  who: { name: string; phone: string; email?: string } = { name: "Aarav Kulkarni", phone: "+91 98450 11201" },
) {
  const c = (op: string, input: unknown = {}) => call(op, input, ws);
  const p = (await c("careers.candidate_create", who)) as Obj;
  await c("careers.candidate_opt_in", {
    id: p.id,
    words: "Yes, go ahead",
    notice: "We will look for jobs for you and message you about them.",
    notice_version: "2026-12-01.v1",
    channel: "whatsapp",
  });
  const said = async (text: string) =>
    ((await c("careers.statement_add", { candidate_id: p.id, kind: "chat", text })) as Obj).id;
  const claim = async (text: string) =>
    (
      (await c("careers.evidence_add", {
        candidate_id: p.id,
        kind: "achievement",
        text,
        statement_id: await said(text),
        quote: text,
      })) as Obj
    ).id;
  const led = await claim("Managed the billing product at Orbit Labs for 3 years");
  await c("careers.candidate_prefer", {
    candidate_id: p.id,
    slot: "roles",
    value: ["Product Manager"],
    source: "chat",
    explicit: true,
    statement_id: await said("product manager jobs"),
    quote: "product manager jobs",
  });
  await c("careers.candidate_prefer", {
    candidate_id: p.id,
    slot: "cities",
    value: ["Bengaluru"],
    source: "chat",
    explicit: true,
    statement_id: await said("Bengaluru only"),
    quote: "Bengaluru only",
  });
  await c("careers.employer_set", {
    candidate_id: p.id,
    domains: [{ domain: "zenith.example", name: "Zenith Corp" }],
    statement_id: await said("I work at Zenith Corp now"),
    quote: "I work at Zenith Corp now",
  });
  if (upTo === "told") return { person: p.id, role: "", app: null as never };
  const card = (await c("careers.profile_card", { id: p.id })) as Obj;
  await c("careers.profile_answer", { candidate_id: p.id, card_id: card.id, answer: "looks right" });
  await c("careers.role_add", {
    company: "Orbit Labs",
    company_domain: "orbitlabs.example",
    title: "Product Manager",
    city: "Bengaluru",
    url: "https://orbitlabs.example/careers/product-manager",
    posted_on: new Date(Date.now() - 2 * 86_400_000).toISOString().slice(0, 10),
    text: "You will own billing and payments and refund flows. Three years of product experience.",
  });
  await c("careers.match", { candidate_id: p.id });
  if (upTo === "matched") return { person: p.id, role: "", app: null as never };
  const list = (await c("careers.shortlist_build", { candidate_id: p.id })) as { roles: Obj[] };
  const o = list.roles[0]!.id;
  await c("careers.shortlist_answer", { opportunity_id: o, answer: "accept" });
  const doc = async (kind: string) => {
    const d = (await c("careers.document_draft", {
      candidate_id: p.id,
      opportunity_id: o,
      kind,
      lines: [
        { kind: "claim", text: "Managed the billing product at Orbit Labs for 3 years", evidence_ids: [led] },
      ],
    })) as Obj;
    await c("careers.document_file", { id: d.id });
    return d.id;
  };
  const app = (await c("careers.application_prepare", {
    opportunity_id: o,
    cv_id: await doc("cv"),
    letter_id: await doc("cover_letter"),
    checklist: ["Notice period: 60 days"],
  })) as Obj & { fingerprint: string };
  return { person: p.id, role: o, app };
}
