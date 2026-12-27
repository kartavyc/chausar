import type { Money } from "@/contracts";

export type ReviewStatus = {
  revision: string;
  agent_id: string | null;
  daily_limit: Money | null;
  counted_micros: number;
  proactive_messages: boolean;
  needs_consent: boolean;
  selection: { provider: string; model: string; seen: string } | null;
};

export interface BackgroundReviewOps {
  "agents.background_reviews": {
    input: { agent_id?: string };
    output: ReviewStatus;
  };
  "agents.set_background_reviews": {
    input: {
      previous: string;
      enable?: {
        agent_id: string;
        seen: string;
        daily_limit: Money;
        allow_reviews: boolean;
        proactive_messages: boolean;
      };
    };
    output: ReviewStatus;
  };
  "agents.background_review_notice": {
    input: { conversation_id: string };
    output: boolean;
  };
}
