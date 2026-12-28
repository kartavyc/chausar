import { useCurrentServer, useWorkspace } from "@/engine";
import { store, useStore } from "@/kit/store";

type Review = "connection" | "usual";
type Attempt = { id: string; outcome: "pending" | Review };
const attempts = store<Record<string, Attempt>>("chausar.start.local-model-review", {});

export function useLocalSetup() {
  const { url } = useCurrentServer();
  const { id } = useWorkspace();
  const scope = JSON.stringify([url, id]);
  const attempt = useStore(attempts, (all) => all[scope]);
  return { scope, attempt };
}

export function beginLocalTest(scope: string) {
  if (attempts.get()[scope]) return;
  const id = crypto.randomUUID();
  // Record the attempt before sending the test. The page may close before there is a reply.
  attempts.set((all) => ({ ...all, [scope]: { id, outcome: "pending" } }));
  return id;
}

export function finishLocalTest(scope: string, id: string, outcome?: Review) {
  const current = attempts.get();
  if (current[scope]?.id !== id) return false;
  const next = { ...current };
  if (outcome) next[scope] = { id, outcome };
  else delete next[scope];
  attempts.set(next);
  return true;
}
