/**
 * A candidate's own record in Chausar. Job search copies each person into the records and files
 * their employer emails under that copy, so reading only the candidate's id would miss them.
 */
import type { SequenceState } from "@/contracts";
import { useOp } from "@/engine";

/** What job search's emails to employers are for, as outreach names it. */
export const APPROACH_PURPOSE = "job_application";
export const isOver = (state: SequenceState) =>
  state === "finished" || state === "replied" || state === "stopped" || state === "bounced";

export function useCandidateRecord(ref: string) {
  const types = useOp("objects.types", {}, { topics: ["object_types"] });
  // Only job search's own type. A workspace may have had a "candidate" type of its own.
  const ours = types.data?.some((x) => x.name === "candidate" && x.managed_by === "careers");
  const found = useOp(
    "objects.query",
    // By their reference, which no two people here share. Never by name.
    { type: "candidate", where: [{ field: "label", op: "eq", value: ref }], limit: 2 },
    { enabled: ours === true },
  );
  const rows = found.data?.rows?.filter((r) => r.type === "candidate" && r.fields.label === ref);
  const error = types.error ?? found.error;
  return {
    id: rows?.length === 1 ? rows[0]!.id : null,
    pending: !error && (ours === undefined || (ours && found.data === undefined)),
    error,
    retry: () => {
      void types.refetch();
      if (ours) void found.refetch();
    },
  };
}
