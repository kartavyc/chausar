import type { Message, TeamAccess } from "@/contracts";

export type ReviewedAttachment = {
  file_id: string;
  version: number;
  sha256: string;
  name: string;
  mime: string;
  size: number;
};

type ForwardSource = {
  source_id: string;
  source_updated_at: number;
  conversation_id: string;
};

export type ForwardReview = {
  destination: { id: string; title: string };
  readers: TeamAccess["readers"];
  pending_invite: boolean;
  text: string;
  attachments: ReviewedAttachment[];
  revision: string;
};

declare module "@/contracts" {
  interface Ops {
    "messages.forward_preview": { input: ForwardSource; output: ForwardReview };
    "messages.forward": {
      input: { source: ForwardSource; revision: string; request_id: string };
      output: Message;
    };
  }
}

export function forwardedAttachments(part: Extract<Message["parts"][number], { type: "team_post" }>) {
  return (part as typeof part & { attachments?: ReviewedAttachment[] }).attachments ?? [];
}
