/** Every operation the UI may call, as the engine generates them. */
import type { Ops as GeneratedOps } from "@/contracts";

type TeamIntegrationPolicy = { team_id: string; allow_personal_integrations: boolean };

// The engine discovers these operations at runtime. Keep the types until the contracts are refreshed.
export type Ops = GeneratedOps & {
  "devices.team_integration_policy": { input: Record<string, never>; output: TeamIntegrationPolicy | null };
  "devices.set_team_integration_policy": { input: TeamIntegrationPolicy; output: TeamIntegrationPolicy };
};
export type OpName = keyof Ops & string;
export type Input<N extends OpName> = Ops[N]["input"];
export type Output<N extends OpName> = Ops[N]["output"];
