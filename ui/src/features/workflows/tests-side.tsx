import { Ellipsis, FlaskConical } from "lucide-react";
import { useState } from "react";
import type { CheckRule, WorkflowTest } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Empty,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Menu,
  Row,
  StateIcon,
  Status,
  Time,
} from "@/kit";
import type { RunLook } from "./overlay";
import { Part, Rules } from "./rows";
import { Side } from "./side";
import { ValuesProvider } from "./values";
import type { Def } from "./model";

/** Examples kept with the workflow, run again after a change to see that it still does the same. */
export function TestsSide({
  workflow,
  def,
  look,
  onShow,
  onClose,
}: {
  workflow: string;
  def: Def;
  look?: RunLook;
  onShow: (run: string) => void;
  onClose: () => void;
}) {
  const tests = useOp("workflows.tests", { id: workflow }, { topics: ["workflow_tests", "workflow_runs"] });
  const run = useAction("workflows.test_run");
  const remove = useAction("workflows.test_remove");
  const [edit, setEdit] = useState<Partial<WorkflowTest> | null>(null);
  if (edit)
    return <Edit workflow={workflow} def={def} test={edit} onClose={onClose} onDone={() => setEdit(null)} />;
  return (
    <Side
      title={t("Tests")}
      onClose={onClose}
      actions={
        tests.data?.length ? (
          <Button size="sm" busy={run.isPending} onClick={() => run.mutate({ workflow_id: workflow })}>
            {t("Run all")}
          </Button>
        ) : undefined
      }
    >
      <div className="flex flex-col gap-3">
        {look && (
          <Button
            className="self-start"
            onClick={() =>
              setEdit({
                title: "",
                input: look.run.input as WorkflowTest["input"],
                trigger_node: look.run.trigger_node ?? undefined,
                pins: {},
                expect: [],
              })
            }
          >
            {t("Keep this run as a test")}
          </Button>
        )}
        <Load
          query={tests}
          isEmpty={(l) => !l.length}
          empty={
            <Empty icon={FlaskConical} title={t("No tests yet")}>
              {t("Try the workflow, open that run, and keep it as a test. Tests never send anything.")}
            </Empty>
          }
        >
          {(list) => (
            <List aria-label={t("Tests")}>
              {list.map((x) => (
                <Row
                  key={x.id}
                  title={x.title}
                  sub={
                    x.last ? (
                      <Status tone={x.last.passed ? "done" : "trouble"}>
                        {x.last.passed ? t("Passed") : t("Did not pass")}
                      </Status>
                    ) : (
                      t("Not run yet")
                    )
                  }
                  meta={x.last && <Time at={x.last.at} />}
                  onOpen={() => setEdit(x)}
                  actions={
                    <Menu
                      label={t("More for {name}", { name: x.title })}
                      trigger={
                        <IconButton
                          icon={Ellipsis}
                          size="sm"
                          label={t("More for {name}", { name: x.title })}
                          plainTip
                        />
                      }
                      items={[
                        {
                          label: t("Run it"),
                          onSelect: () => run.mutate({ workflow_id: workflow, id: x.id }),
                        },
                        x.last && {
                          label: t("Show its last run"),
                          onSelect: () => onShow(x.last?.run_id ?? ""),
                        },
                        "separator",
                        { label: t("Remove"), danger: true, onSelect: () => remove.mutate({ id: x.id }) },
                      ]}
                    />
                  }
                >
                  {x.last && !x.last.passed && (
                    <ul className="pb-2 text-sm">
                      {x.last.checks.map((c, i) => (
                        <li key={i} className="flex items-start gap-2 py-0.5">
                          <StateIcon tone={c.ok ? "done" : "trouble"} className="mt-0.5" />
                          {c.text}
                        </li>
                      ))}
                    </ul>
                  )}
                </Row>
              ))}
            </List>
          )}
        </Load>
      </div>
    </Side>
  );
}

function Edit({
  workflow,
  def,
  test,
  onDone,
  onClose,
}: {
  workflow: string;
  def: Def;
  test: Partial<WorkflowTest>;
  onDone: () => void;
  onClose: () => void;
}) {
  const [title, setTitle] = useState(test.title ?? "");
  const [expect, setExpect] = useState<CheckRule[]>(test.expect ?? []);
  const save = useAction("workflows.test_save", { onSuccess: onDone });
  const last = def.nodes.findLast((n) => n.kind === "end") ?? def.nodes.at(-1);
  return (
    <Side title={test.id ? t("Change the test") : t("New test")} onClose={onClose}>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (!title.trim()) return;
          save.mutate({
            id: test.id,
            workflow_id: workflow,
            title: title.trim(),
            input: test.input ?? {},
            trigger_node: test.trigger_node ?? undefined,
            pins: test.pins ?? {},
            expect,
          });
        }}
      >
        <Field label={t("Name")}>
          <Input
            autoFocus
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder={t("For example: a reply with a question")}
          />
        </Field>
        <ValuesProvider workflow={workflow} node={last?.id ?? ""} def={def}>
          <Part title={t("It passes when")} hint={t("Without any, it only has to finish.")}>
            <Rules rules={expect} onChange={setExpect} />
          </Part>
        </ValuesProvider>
        <p className="text-sm text-mute">
          {tn(
            Object.keys(test.input ?? {}).length,
            "It starts with 1 value from the run you kept.",
            "It starts with {n} values from the run you kept.",
          )}
        </p>
        <div className="flex gap-2">
          <Button
            type="submit"
            kind="primary"
            busy={save.isPending}
            why={title.trim() ? undefined : t("Give it a name first.")}
          >
            {t("Save")}
          </Button>
          <Button onClick={onDone}>{t("Back")}</Button>
        </div>
      </form>
    </Side>
  );
}
