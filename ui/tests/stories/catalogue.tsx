import { Search } from "lucide-react";
import { useRef, useState } from "react";
import { Button, IconButton } from "@/kit/button";
import { Field, Input, SearchField } from "@/kit/field";
import { Dialog, TipProvider } from "@/kit/overlay";
import { Progress } from "@/kit/progress";
import { Empty } from "@/kit/states";
import { StateLabel } from "@/kit/status";

const states = ["queued", "working", "needs_you", "uncertain", "done", "failed"] as const;

/** Local state only: these examples never call the engine or perform an operation. */
export function Catalogue() {
  const [name, setName] = useState("");
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const [count, setCount] = useState(2);
  return (
    <TipProvider>
      <main className="h-full overflow-auto p-6">
        <div className="mx-auto flex max-w-3xl flex-col gap-8 pb-10">
          <header>
            <h1 className="text-xl font-semibold">Kit catalogue</h1>
            <p className="mt-2 text-fg2">Synthetic examples. Changes stay on this page.</p>
          </header>
          <section aria-labelledby="actions-title" className="flex flex-col gap-3">
            <h2 id="actions-title" className="text-lg font-semibold">
              Actions
            </h2>
            <p>Use one primary action per view. Name icon buttons; explain unavailable actions in words.</p>
            <div className="flex flex-wrap items-center gap-3">
              <Button kind="primary" onClick={() => setCount((n) => Math.min(n + 1, 5))}>
                Add step
              </Button>
              <Button onClick={() => setCount(2)}>Reset</Button>
              <Button why="Finish the sample first">Continue</Button>
              <Button busy>Working</Button>
              <IconButton
                icon={Search}
                label="Open sample dialog"
                onClick={(event) => {
                  opener.current = event.currentTarget;
                  setOpen(true);
                }}
              />
            </div>
            <p>{count} of 5 sample steps</p>
            <Progress value={count} of={5} label="Sample steps" />
          </section>
          <section aria-labelledby="fields-title" className="flex flex-col gap-3">
            <h2 id="fields-title" className="text-lg font-semibold">
              Fields
            </h2>
            <p>Keep labels visible and associate hints or errors with the control.</p>
            <Field
              label="Sample name"
              hint="Enter any fictional name."
              error={name.length > 20 ? "Use 20 characters or fewer." : undefined}
            >
              <Input value={name} onChange={(event) => setName(event.target.value)} />
            </Field>
            <SearchField value={query} onChange={setQuery} placeholder="Search sample states" />
          </section>
          <section aria-labelledby="states-title" className="flex flex-col gap-3">
            <h2 id="states-title" className="text-lg font-semibold">
              States
            </h2>
            <p>Say the state in words, not colour alone. Progress needs a label and figures.</p>
            <div className="flex flex-wrap gap-4">
              {states
                .filter((state) => state.includes(query.trim().toLowerCase().replaceAll(" ", "_")))
                .map((state) => (
                  <StateLabel key={state} state={state} />
                ))}
            </div>
            <Empty title="No sample items">This is an empty state with an explanation.</Empty>
          </section>
          <section aria-labelledby="dialog-title" className="flex flex-col gap-3">
            <h2 id="dialog-title" className="text-lg font-semibold">
              Dialog
            </h2>
            <p>
              Give a dialog a title, describe the choice, and put its primary action last. Escape closes it.
            </p>
            <div>
              <Button
                onClick={(event) => {
                  opener.current = event.currentTarget;
                  setOpen(true);
                }}
              >
                Open sample dialog
              </Button>
            </div>
          </section>
          <Dialog
            open={open}
            onOpenChange={setOpen}
            returnTo={opener}
            title="Sample dialog"
            about="This only changes local page state."
            actions={
              <>
                <Button onClick={() => setOpen(false)}>Cancel</Button>
                <Button kind="primary" onClick={() => setOpen(false)}>
                  Done
                </Button>
              </>
            }
          >
            <p>Nothing is saved or sent.</p>
          </Dialog>
        </div>
      </main>
    </TipProvider>
  );
}
