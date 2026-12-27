/** Server-defined operations used until the next contract export. */
export type TeamNameTarget = { device_id: string; email: string };
type TeamNameReview = { review: string; workspace_name: string; email: string; device_name: string };
export type TeamNameAssignment = Omit<TeamNameReview, "review"> & { id: string; expires_at: number | null };
type TeamNameStatus = {
  can_manage: boolean;
  can_offer: boolean;
  can_rename: boolean;
  devices: { device_id: string; device_name: string }[];
  offer: TeamNameAssignment | null;
  grant: TeamNameAssignment | null;
  check_url: string | null;
};
type TeamNameId = { id: string };
type TeamNameDone = { ok: boolean };
type TeamNameEmpty = Record<string, never>;

export interface TeamNameOps {
  "team_names.status": { input: TeamNameEmpty; output: TeamNameStatus | null };
  "team_names.review": { input: TeamNameTarget; output: TeamNameReview };
  "team_names.offer": { input: { target: TeamNameTarget; review: string }; output: TeamNameDone };
  "team_names.cancel": { input: TeamNameId; output: TeamNameDone };
  "team_names.request_code": {
    input: TeamNameId & { proof: string };
    output: { request_id: string; expires_at: number };
  };
  "team_names.accept": { input: TeamNameId & { request_id: string; code: string }; output: TeamNameDone };
  "team_names.reclaim": { input: TeamNameId; output: TeamNameDone };
  "team_names.rename": {
    input: { grant_id: string; name: string; expected_name: string };
    output: TeamNameDone;
  };
}
