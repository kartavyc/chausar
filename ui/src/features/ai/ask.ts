/**
 * Choosing an AI ends with one short real question, which the engine asks. An accepted key or a
 * signed-in account is not proof: it may have no credit, or no model that replies.
 */
import { useQueryClient } from "@tanstack/react-query";
import { type Input, type Provider, useCall, useCurrentServer, useWorkspace } from "@/engine";
import { store, useStore } from "@/kit";

/** Kept outside the rows, because a row moves to another list as soon as its AI is chosen. */
type Progress = "connect" | "test" | "allow";
type Activity = Record<string, Progress>;
const talk = store<Record<string, Activity>>(null, {});
const idle: Activity = {};

function useScope() {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  return JSON.stringify([server.id, server.url, server.login?.key, workspace.id]);
}

export function useAsking() {
  const scope = useScope();
  return useStore(talk, (all) => all[scope] ?? idle);
}

/** It was chosen and one of its models has really replied. */
export const hasAnswered = (p: Provider) => p.connected && Boolean(p.answered_at);
export const works = (p: Provider) => hasAnswered(p) && p.state === "ready" && p.works_here !== false;

export function useAsk() {
  const call = useCall();
  const client = useQueryClient();
  const scope = useScope();
  const run = async <T>(id: string, step: Progress, f: () => Promise<T>): Promise<T> => {
    talk.set((v) => ({ ...v, [scope]: { ...v[scope], [id]: step } }));
    try {
      return await f();
    } finally {
      // The list first, so the old state is never seen between the two.
      await client.invalidateQueries({ queryKey: ["providers.list"] }).catch(() => {});
      talk.set((v) => {
        const active = { ...v[scope] };
        delete active[id];
        const rest = { ...v, [scope]: active };
        if (!Object.keys(active).length) delete rest[scope];
        return rest;
      });
    }
  };
  return {
    /** Choose it. Throws what the engine said when the key or address was refused. */
    connect: (input: Input<"providers.connect">) =>
      run(input.id, "connect", () => call("providers.connect", input)),
    /** Ask again. `message` says what went wrong, also when the AI itself is not to blame. */
    ask: (id: string, model?: string, save?: (p: Provider) => Promise<void>) =>
      run(id, "test", async () => {
        const result = await call("providers.test", { id, model });
        if (result.ok && save) {
          try {
            await save(result.provider);
          } finally {
            await client.invalidateQueries({ queryKey: ["providers.choices"] });
          }
        }
        return result;
      }),
    /** Let a shut-in program reach these addresses as well; it is then asked again if it had failed. */
    allow: (input: Input<"providers.set_hosts">) =>
      run(input.id, "allow", () => call("providers.set_hosts", input)),
    asking: (id: string) => Boolean(talk.get()[scope]?.[id]),
  };
}
