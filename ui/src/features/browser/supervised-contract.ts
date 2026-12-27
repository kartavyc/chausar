// Temporary bridge for engines with supervised sharing before contract generation.
export type SupervisedProfile = { id: string; name: string; open: boolean };
export type SiteAssignment = { id: string; origin: string; agent_id: string };
export type SitePreview = {
  review: string;
  origin: string;
  profile_name: string;
  recipient: { conversation_id: string; conversation_title: string; agent_id: string; agent_name: string };
  excerpts: { stamp: string; text: string }[];
};

type ProfileId = { profile: string };
type GrantId = ProfileId & { assignment: string };
type Done = { ok: boolean };

export type SupervisedBrowserOps = {
  "browser.supervised_profiles": { input: Record<string, never>; output: SupervisedProfile[] };
  "browser.supervised_create": { input: { name: string }; output: SupervisedProfile };
  "browser.supervised_assignments": { input: ProfileId; output: SiteAssignment[] };
  "browser.supervised_assign": {
    input: ProfileId & { origin: string; agent: string };
    output: SiteAssignment;
  };
  "browser.supervised_revoke": { input: GrantId; output: Done };
  "browser.supervised_open": { input: GrantId; output: Done };
  "browser.supervised_close": { input: ProfileId; output: Done };
  "browser.supervised_forget": { input: ProfileId; output: Done };
  "browser.supervised_review": { input: GrantId & { conversation: string }; output: SitePreview };
  "browser.supervised_share": {
    input: { review: string; stamp: string; question: string };
    output: { run_id: string };
  };
};
