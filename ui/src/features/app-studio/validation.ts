/** Checks are loaded from untrusted files, including before they have passed through app_studio.change. */
import type { TestAssertion, TestStep } from "./model";

export function validStateKey(key: unknown): key is string {
  return (
    typeof key === "string" &&
    /^[a-zA-Z0-9_]{1,40}$/.test(key) &&
    !Object.hasOwn(Object.prototype, key) &&
    key !== "prototype"
  );
}

const object = (v: unknown): v is Record<string, unknown> =>
  !!v && typeof v === "object" && !Array.isArray(v);
const simple = (v: unknown) => typeof v === "string" && /^[a-zA-Z0-9_-]{1,48}$/.test(v);

export function validStep(step: unknown): step is TestStep {
  if (!object(step) || !simple(step.blockId)) return false;
  switch (step.kind) {
    case "increment":
    case "decrement":
      return (
        step.times === undefined ||
        (typeof step.times === "number" && Number.isInteger(step.times) && step.times > 0 && step.times <= 20)
      );
    case "press_action":
    case "toggle":
      return true;
    case "add_item":
      return typeof step.label === "string" && !!step.label.trim();
    case "type":
      return typeof step.text === "string";
    case "choose":
      return typeof step.value === "string";
    case "toggle_item":
      return Number.isSafeInteger(step.index) && Number(step.index) >= 0;
    case "press_key":
      return step.key === "Enter" || step.key === "ArrowUp" || step.key === "ArrowDown";
    default:
      return false;
  }
}

export function validAssertion(assertion: unknown): assertion is TestAssertion {
  if (!object(assertion)) return false;
  const value = assertion.expected;
  switch (assertion.kind) {
    case "metric_equals":
      return simple(assertion.blockId) && typeof value === "string";
    case "list_length":
    case "list_done_count":
      return validStateKey(assertion.stateKey) && Number.isSafeInteger(value) && Number(value) >= 0;
    case "state_equals":
      return (
        validStateKey(assertion.stateKey) &&
        (Number.isFinite(value) || typeof value === "boolean" || typeof value === "string")
      );
    default:
      return false;
  }
}
