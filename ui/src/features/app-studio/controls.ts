/** The local tester can only use actions available on the same preview control. */
import {
  MAX_ITEMS,
  type ActionButtonBlock,
  type AppState,
  type ChecklistBlock,
  type ChoiceBlock,
  type CounterBlock,
  type LocalPreviewAction,
  type TextInputBlock,
} from "./model";

export function counterAction(
  block: CounterBlock,
  state: AppState,
  direction: 1 | -1,
): LocalPreviewAction | null {
  const raw = state[block.stateKey];
  const value = typeof raw === "number" ? raw : 0;
  if (direction === 1 ? value >= (block.max ?? Number.MAX_VALUE) : value <= (block.min ?? -Number.MAX_VALUE))
    return null;
  return {
    type: "increment",
    key: block.stateKey,
    delta: direction * (block.step ?? 1),
    min: block.min,
    max: block.max,
  };
}

export function inputLimit(block: TextInputBlock) {
  return block.addToListKey ? 200 : 2048;
}

export function acceptsText(block: TextInputBlock, text: string) {
  return text.length <= inputLimit(block) && !/[\r\n]/.test(text);
}

export function listInput(block: TextInputBlock, state: AppState) {
  const value = state[block.stateKey];
  const text = typeof value === "string" ? value : "";
  const list = block.addToListKey && state[block.addToListKey];
  const full = Array.isArray(list) && list.length >= MAX_ITEMS;
  const invalid = !acceptsText(block, text);
  const action: LocalPreviewAction | null =
    block.addToListKey && block.addToListKey !== block.stateKey && !full && !invalid && text.trim()
      ? { type: "add_item", listKey: block.addToListKey, label: text, clearTextKey: block.stateKey }
      : null;
  return { text, full, invalid, action };
}

export function selectedOption(block: ChoiceBlock, state: AppState) {
  const value = state[block.stateKey];
  return typeof value === "string" ? value : (block.options[0]?.value ?? "");
}

export function visibleItems(block: ChecklistBlock, state: AppState) {
  const list = state[block.stateKey];
  const filter = block.filterKey && state[block.filterKey];
  return Array.isArray(list)
    ? list.filter((item) => (filter === "open" ? !item.done : filter === "done" ? item.done : true))
    : [];
}

export function buttonAction(block: ActionButtonBlock): LocalPreviewAction | null {
  if (block.action === "reset_state") return { type: "reset" };
  if (!block.stateKey) return null;
  switch (block.action) {
    case "clear_done":
      return { type: "clear_done", listKey: block.stateKey };
    case "set_state":
      return block.value === undefined ? null : { type: "set", key: block.stateKey, value: block.value };
    case "increment":
      return { type: "increment", key: block.stateKey, delta: block.delta ?? 1 };
  }
}
