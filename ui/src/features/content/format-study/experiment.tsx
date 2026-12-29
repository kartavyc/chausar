import { useState } from "react";
import { t } from "@/i18n";
import { Button, Checkbox, Field, Input, Select } from "@/kit";
import { BriefForm, CHANNEL } from "../campaign";
import type { compare } from "./compare";
import { clean, names, parts, tags, type Part } from "./observations";
import { options } from "./entry";

export const emptyPlan = {
  hook: "",
  promise: "",
  sequence: "",
  proof: "",
  turn: "",
  response: "",
  variable: "hook" as Part,
  alternative: "",
  channel: "",
  goal: "",
  rule: "",
};
export type Plan = typeof emptyPlan;
export function validPlan(p: Plan) {
  return (
    p &&
    Object.keys(p).length === Object.keys(emptyPlan).length &&
    Object.keys(emptyPlan).every((k) => {
      const value = p[k as keyof Plan];
      return typeof value === "string" && value.length <= 240;
    }) &&
    parts.includes(p.variable) &&
    (!p.channel || Object.hasOwn(CHANNEL, p.channel))
  );
}

export function experiment(p: Plan) {
  return [
    ...parts.map((k) => t(names[k]) + " · " + p[k].trim()),
    t("Change only {part}. A uses “{a}”. B uses “{b}”.", {
      part: t(names[p.variable]),
      a: p[p.variable].trim(),
      b: p.alternative.trim(),
    }),
    t(
      "Keep the audience, timing, distribution and all other parts alike. Count unique buyers separately for A and B.",
    ),
    p.rule.trim(),
  ].join(" ");
}

export function Experiment({
  signal,
  plan,
  update,
}: {
  signal: ReturnType<typeof compare>["signal"];
  plan: Plan;
  update: (plan: Plan) => void;
}) {
  const [reviewed, check] = useState(false);
  const [handoff, open] = useState(false);
  const guide = {
    hook: t("Your opening line"),
    promise: t("What the buyer will learn"),
    sequence: t("Order of steps or scenes"),
    proof: t("Your own evidence or demonstration"),
    turn: t("What changes the buyer’s mind"),
    response: t("What to do next"),
  };
  function change(patch: Partial<Plan>) {
    check(false);
    update({ ...plan, ...patch });
  }
  function field(k: Exclude<keyof Plan, "variable" | "channel">, label: string) {
    return (
      <Field key={k} label={label}>
        <Input maxLength={240} value={plan[k]} onChange={(e) => change({ [k]: e.target.value })} />
      </Field>
    );
  }
  const why = Object.values(plan).some((v) => !v.trim())
    ? t("Complete your brief and test plan first.")
    : clean(plan.alternative) === clean(plan[plan.variable])
      ? t("Give B a different version of the selected part.")
      : !reviewed && t("Check your wording and evidence first.");
  return (
    <div className="space-y-4">
      <p className="text-fg2">
        {signal
          ? t("One idea to test is {part} · {tag}. Use your own words, material and verifiable claims.", {
              part: t(names[signal.part]),
              tag: t(tags[signal.part][signal.tag]!),
            })
          : t("There is no repeated difference to rely on yet. Start with your own idea and evidence.")}
      </p>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("Your campaign channel")}>
          <Select
            value={plan.channel}
            options={options(CHANNEL)}
            onChange={(channel) => change({ channel })}
          />
        </Field>
        {field("goal", t("Buyer outcome to measure"))}
        {parts.map((k) => field(k, t(names[k]) + " · " + guide[k]))}
      </div>
      <fieldset className="space-y-2 border-t border-line pt-3">
        <legend className="pr-2 font-medium">{t("Test one change")}</legend>
        <Field label={t("Part to change")}>
          <Select
            value={plan.variable}
            options={parts.map((value) => ({ value, label: t(names[value]) }))}
            onChange={(variable) => change({ variable, alternative: "" })}
          />
        </Field>
        <p className="wrap-anywhere">
          {t("A · Your usual version")} · {plan[plan.variable].trim() || guide[plan.variable]}
        </p>
        {field("alternative", t("B · New {part}", { part: t(names[plan.variable]) }))}
        {field("rule", t("Target, deadline and how to count a qualified buyer"))}
        <p className="text-fg2">
          {t(
            "Keep the audience, timing, distribution and all other parts alike. Count unique buyers separately for A and B.",
          )}
        </p>
      </fieldset>
      <Checkbox
        checked={reviewed}
        onChange={check}
        label={t("I checked my claims, permission to use the material and that only one part changes.")}
      />
      <p className="text-fg2">
        {t(
          "Review your brief and choose the audience before saving. Only your writing and test plan go into the campaign.",
        )}
      </p>
      <Button kind="primary" why={why} onClick={() => open(true)}>
        {t("Review in campaign")}
      </Button>
      {handoff && (
        <BriefForm
          initial={{
            channel: plan.channel,
            goal: plan.goal.trim(),
            offer: plan.promise.trim(),
            direction: experiment(plan),
          }}
          onClose={() => open(false)}
        />
      )}
    </div>
  );
}
