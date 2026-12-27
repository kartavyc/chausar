type TeamsSyncStatus = { enabled: boolean; checked_at?: number | null };

type TeamsReply = { thread_id: string; reply_revision: string; text: string };

export type TeamsReview = TeamsReply & {
  from: string;
  to: string;
  recipient: string;
  expires_at: number;
  proof: string;
};

declare module "@/contracts" {
  interface Ops {
    "connections.teams_sync_status": { input: { id: string }; output: TeamsSyncStatus };
    "connections.teams_sync_set": {
      input: { id: string; account_id: string; enabled: boolean };
      output: TeamsSyncStatus;
    };
    "inbox.teams_review": { input: TeamsReply; output: TeamsReview };
    "inbox.teams_reply": { input: TeamsReview; output: import("@/contracts").InboxMessage };
  }
}
