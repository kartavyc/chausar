import { expect, test } from "vitest";
import { readView } from "../../src/kit/view/spec";

const field = { name: "postal_code", label: "Postal PIN code", kind: "text" };
const form = {
  type: "form",
  label: "Add a delivery",
  fields: [field],
  submit: { op: "tasks.create", input: {} },
};

test("a chat form can collect ordinary delivery information", () => {
  expect(readView(form)?.type).toBe("form");
  expect(
    readView({
      ...form,
      fields: [
        field,
        {
          name: "delivery",
          label: "Time",
          kind: "select",
          options: ["Morning", "Afternoon"],
          value: "Morning",
        },
      ],
    })?.type,
  ).toBe("form");
});

test("refuse private prompts, conflicting fields and invalid defaults as a whole", () => {
  for (const patch of [
    { hint: "Enter your O.T.P." },
    { name: "apiKey" },
    { label: "UPI PIN" },
    { name: "__proto__" },
    { name: "constructor" },
    { hint: "पासवर्ड" },
    { options: ["Bank pass-code"] },
    { value: "private key" },
    { kind: "number", value: "1e9999" },
    { kind: "select", options: ["Open"], value: "Closed" },
    { kind: "multi_select", options: ["Open", "Open"] },
  ]) {
    expect(readView({ ...form, fields: [{ ...field, ...patch }] })).toBeNull();
  }
  for (const fields of [
    [field, { ...field, name: "POSTAL_CODE" }],
    [field, null],
    [field, { ...field, name: "extra", kind: "password" }],
  ])
    expect(readView({ ...form, fields })).toBeNull();
  expect(readView({ ...form, label: "Confirm password" })).toBeNull();
  expect(readView({ ...form, submit: { ...form.submit, input: { postal_code: "Hidden" } } })).toBeNull();
});
