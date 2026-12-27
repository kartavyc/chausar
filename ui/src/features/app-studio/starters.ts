/**
 * Fictional starter mini apps that work immediately without any model turn.
 */
import type { AppBlueprint } from "./model";

export type StarterTemplate = {
  id: string;
  name: string;
  summary: string;
  create: (projectTitle: string) => AppBlueprint;
};

export const STARTERS: StarterTemplate[] = [
  {
    id: "order-pad",
    name: "Order intake pad",
    summary: "Track pack quantity, delivery mode, rush flag and items to pack.",
    create: (projectTitle) => ({
      schemaVersion: 1,
      title: projectTitle || "Kaveri Tea Counter",
      subtitle: "Local order intake helper for daily counter requests.",
      accent: "jade",
      initialState: {
        boxes: 2,
        delivery: "pickup",
        rush: false,
        customer_note: "",
        filter: "all",
        items: [
          { id: "item_1", label: "Assam loose leaf 500g", done: false },
          { id: "item_2", label: "Cardamom gift tin", done: true },
        ],
      },
      blocks: [
        {
          id: "metric_boxes",
          type: "metric",
          label: "Boxes",
          stateKey: "boxes",
          aggregation: "value",
        },
        {
          id: "metric_open",
          type: "metric",
          label: "Items left to pack",
          stateKey: "items",
          aggregation: "list_open",
        },
        {
          id: "boxes_counter",
          type: "counter",
          label: "Order boxes",
          stateKey: "boxes",
          step: 1,
          min: 0,
          max: 50,
        },
        {
          id: "delivery_mode",
          type: "choice",
          label: "Fulfilment",
          stateKey: "delivery",
          options: [
            { value: "pickup", label: "Counter pickup" },
            { value: "courier", label: "Local courier" },
          ],
        },
        {
          id: "rush_toggle",
          type: "toggle",
          label: "Same-day rush",
          stateKey: "rush",
          hint: "Mark orders that leave before 4 PM.",
        },
        {
          id: "item_input",
          type: "text_input",
          label: "Add item to pack",
          stateKey: "customer_note",
          placeholder: "For example, Darjeeling tin",
          addToListKey: "items",
          addLabel: "Add item",
        },
        {
          id: "filter_choice",
          type: "choice",
          label: "Show items",
          stateKey: "filter",
          options: [
            { value: "all", label: "All" },
            { value: "open", label: "Open" },
            { value: "done", label: "Packed" },
          ],
        },
        {
          id: "pack_list",
          type: "checklist",
          label: "Packing checklist",
          stateKey: "items",
          filterKey: "filter",
          emptyText: "No items match this view.",
        },
        {
          id: "clear_packed",
          type: "action_button",
          label: "Clear packed items",
          action: "clear_done",
          stateKey: "items",
        },
        {
          id: "summary_note",
          type: "note",
          label: "Order summary",
          text: "Boxes: {{boxes}} | Mode: {{delivery}} | Rush: {{rush}}",
        },
      ],
      checks: [
        {
          id: "check_add_and_count",
          name: "Increase boxes and add a new item",
          steps: [
            { kind: "increment", blockId: "boxes_counter", times: 2 },
            { kind: "toggle", blockId: "rush_toggle" },
            { kind: "choose", blockId: "delivery_mode", value: "courier" },
            { kind: "add_item", blockId: "item_input", label: "Masala chai pack" },
          ],
          assertions: [
            { kind: "state_equals", stateKey: "boxes", expected: 4 },
            { kind: "state_equals", stateKey: "rush", expected: true },
            { kind: "state_equals", stateKey: "delivery", expected: "courier" },
            { kind: "list_length", stateKey: "items", expected: 3 },
            { kind: "metric_equals", blockId: "metric_open", expected: "2" },
          ],
        },
        {
          id: "check_clear_packed",
          name: "Mark first item packed and clear completed items",
          steps: [
            { kind: "toggle_item", blockId: "pack_list", index: 0 },
            { kind: "press_action", blockId: "clear_packed" },
          ],
          assertions: [
            { kind: "list_length", stateKey: "items", expected: 0 },
            { kind: "metric_equals", blockId: "metric_open", expected: "0" },
          ],
        },
      ],
    }),
  },
  {
    id: "quote-calc",
    name: "Quick quote calculator",
    summary: "Estimate a local print or service job from quantity, rate, rush fee and discount.",
    create: (projectTitle) => ({
      schemaVersion: 1,
      title: projectTitle || "Narmada Print Estimator",
      subtitle: "Local deterministic quote helper without external pricing calls.",
      accent: "ink",
      initialState: {
        units: 10,
        rate: 250,
        rush: false,
        discount: "none",
      },
      blocks: [
        {
          id: "metric_quote",
          type: "metric",
          label: "Estimated total",
          stateKey: "units",
          aggregation: "quote_total",
          factorKey: "rate",
          rushKey: "rush",
          rushBonus: 500,
          discountKey: "discount",
          prefix: "INR ",
        },
        {
          id: "units_counter",
          type: "counter",
          label: "Quantity",
          stateKey: "units",
          step: 5,
          min: 1,
          max: 500,
        },
        {
          id: "rate_counter",
          type: "counter",
          label: "Rate per unit",
          stateKey: "rate",
          step: 50,
          min: 50,
          max: 5000,
        },
        {
          id: "discount_choice",
          type: "choice",
          label: "Discount tier",
          stateKey: "discount",
          options: [
            { value: "none", label: "Standard" },
            { value: "repeat", label: "Repeat (10%)" },
            { value: "bulk", label: "Bulk (15%)" },
          ],
        },
        {
          id: "rush_toggle",
          type: "toggle",
          label: "Add express handling (+500)",
          stateKey: "rush",
        },
        {
          id: "reset_quote",
          type: "action_button",
          label: "Reset defaults",
          action: "reset_state",
        },
      ],
      checks: [
        {
          id: "check_quote_math",
          name: "Calculate quote with rush handling and repeat discount",
          steps: [
            { kind: "increment", blockId: "units_counter", times: 2 },
            { kind: "toggle", blockId: "rush_toggle" },
            { kind: "choose", blockId: "discount_choice", value: "repeat" },
          ],
          assertions: [
            { kind: "state_equals", stateKey: "units", expected: 20 },
            { kind: "metric_equals", blockId: "metric_quote", expected: "INR 4950" },
          ],
        },
      ],
    }),
  },
  {
    id: "shift-checklist",
    name: "Daily shift checklist",
    summary: "Run through opening and closing steps with filterable progress.",
    create: (projectTitle) => ({
      schemaVersion: 1,
      title: projectTitle || "Surya Desk Handover",
      subtitle: "Track opening tasks and shift notes locally.",
      accent: "amber",
      initialState: {
        draft_task: "",
        view_filter: "all",
        shift_ready: false,
        tasks: [
          { id: "task_1", label: "Check counter float", done: true },
          { id: "task_2", label: "Confirm courier pickup slot", done: false },
          { id: "task_3", label: "Review pending follow-ups", done: false },
        ],
      },
      blocks: [
        {
          id: "metric_done",
          type: "metric",
          label: "Completed",
          stateKey: "tasks",
          aggregation: "list_done",
        },
        {
          id: "metric_open",
          type: "metric",
          label: "Remaining",
          stateKey: "tasks",
          aggregation: "list_open",
        },
        {
          id: "task_input",
          type: "text_input",
          label: "New shift task",
          stateKey: "draft_task",
          placeholder: "Add a checklist item",
          addToListKey: "tasks",
          addLabel: "Add task",
        },
        {
          id: "view_choice",
          type: "choice",
          label: "Filter",
          stateKey: "view_filter",
          options: [
            { value: "all", label: "All" },
            { value: "open", label: "Open" },
            { value: "done", label: "Done" },
          ],
        },
        {
          id: "task_list",
          type: "checklist",
          label: "Shift tasks",
          stateKey: "tasks",
          filterKey: "view_filter",
          emptyText: "Nothing left in this filter.",
        },
        {
          id: "ready_toggle",
          type: "toggle",
          label: "Ready for handover",
          stateKey: "shift_ready",
        },
      ],
      checks: [
        {
          id: "check_complete_shift",
          name: "Add a task and mark it complete",
          steps: [
            { kind: "add_item", blockId: "task_input", label: "Lock storage cabinet" },
            { kind: "toggle_item", blockId: "task_list", index: 3 },
            { kind: "toggle", blockId: "ready_toggle" },
          ],
          assertions: [
            { kind: "list_length", stateKey: "tasks", expected: 4 },
            { kind: "list_done_count", stateKey: "tasks", expected: 2 },
            { kind: "state_equals", stateKey: "shift_ready", expected: true },
          ],
        },
      ],
    }),
  },
];

export function starterById(id: string): StarterTemplate {
  return STARTERS.find((s) => s.id === id) ?? STARTERS[0]!;
}
