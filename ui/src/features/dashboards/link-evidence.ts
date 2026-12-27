import type { Object as RecordRow, Whose } from "@/contracts";
import { asError, EngineError, type useCall } from "@/engine";
import { t } from "@/i18n";

type Call = ReturnType<typeof useCall>;
type Target = Pick<RecordRow, "id" | "type" | "title" | "version" | "archived" | "merged_into">;
export const evidenceLimit = 12;

export async function readLinkEvidence(call: Call, id: string, signal?: AbortSignal) {
  const record = await call("objects.get", { id }, signal);
  const [kind, evidence] = await Promise.all([
    call("objects.type_get", { name: record.type }, signal),
    call("objects.whose", { id }, signal),
  ]);
  const differences = evidence.filter(
    ({ remembered, now }) => remembered.length !== now.length || remembered.some((id) => !now.includes(id)),
  );
  const ids = new Set(
    differences.flatMap(({ remembered, now }) => [
      ...remembered.slice(0, evidenceLimit),
      ...now.slice(0, evidenceLimit),
    ]),
  );
  const targets = new Map<string, Target>();
  await Promise.all(
    [...ids].map(async (id) => {
      const target = await call("objects.get", { id }, signal).catch((error) => {
        if (["not_found", "denied"].includes(asError(error).code)) return undefined;
        throw error;
      });
      if (target?.workspace_id === record.workspace_id) {
        const { type, title, version, archived, merged_into } = target;
        targets.set(id, { id, type, title, version, archived, merged_into });
      }
    }),
  );
  return { record, kind, differences, targets };
}

export type LinkEvidence = Awaited<ReturnType<typeof readLinkEvidence>>;

export function corrections({ record, kind, targets }: LinkEvidence, diff: Whose) {
  // The remembered target is evidence for the owner to review. Only change a
  // declared direct link, leaving links through other records to their own editors.
  if (record.archived || record.merged_into || kind.managed || kind.managed_by || kind.change_with) return [];
  if (diff.remembered.length !== 1 || diff.now.length > evidenceLimit) return [];
  const to = targets.get(diff.remembered[0]!);
  if (!to || to.archived || to.merged_into || to.type !== diff.type || to.id === record.id) return [];

  return kind.fields.flatMap((field) => {
    if (
      !diff.fields.includes(field.key) ||
      field.removed ||
      field.written_by ||
      field.kind !== "relation" ||
      field.cardinality === "many" ||
      (field.to?.length && !field.to.includes(to.type))
    )
      return [];
    const value = record.fields[field.key];
    const from = typeof value === "string" && diff.now.includes(value) ? targets.get(value) : undefined;
    if (!from || from.type !== to.type || from.id === to.id) return [];
    return [
      {
        field,
        from,
        to,
        // Compare the reviewed evidence again, even when another record was the one that changed.
        seen: JSON.stringify([record.version, kind.version, diff, from.id, from.version, to.id, to.version]),
      },
    ];
  });
}

export type LinkCorrection = ReturnType<typeof corrections>[number];

export function changedEvidence() {
  return new EngineError({
    code: "conflict",
    message: t("The record or link evidence changed. Review the current links before saving."),
  });
}
