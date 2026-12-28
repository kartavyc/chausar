import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
// It only reads the mocked caller, so no renderer is needed.
import { useFile as files } from "@/features/workflows/file";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({ call: vi.fn(), go: vi.fn(), toast: vi.fn(), toastError: vi.fn() }));

vi.mock("@/engine", () => ({ useCall: () => fixture.call }));
vi.mock("@/shell/router", () => ({ go: fixture.go }));
vi.mock("@/kit", () => ({ toast: fixture.toast, toastError: fixture.toastError }));

const open = () => files().open(new File(['{"format":"chausar.workflow"}'], "shared.json"));
const problem = (message: string, more: object = {}) => ({
  severity: "error",
  code: "missing_input",
  field: "input",
  fix: "",
  message,
  ...more,
});

describe("workflow files", () => {
  beforeEach(() => vi.clearAllMocks());
  afterEach(() => {
    prefs.set((v) => ({ ...v, language: "en" }));
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it.each([
    problem("This step needs an account."),
    problem("This folder filter is incomplete.", { field: "folder_id" }),
    problem("Filled in while it runs.", { code: "chosen_later", field: "input.from.connection_id" }),
  ])("says to choose accounts after importing: $message", async (found) => {
    fixture.call.mockResolvedValue({ id: "wf_copy", problems: [found] });
    await open();
    expect(fixture.go).toHaveBeenCalledWith("/workflows/wf_copy");
    expect(fixture.toast).toHaveBeenCalledWith(
      expect.objectContaining({ title: "Choose accounts before publishing", stay: true }),
    );
  });

  it("stays quiet when nothing about an account is waiting", async () => {
    fixture.call.mockResolvedValue({
      id: "wf_copy",
      problems: [
        problem("It has no question."),
        problem("Filled in while it runs.", { code: "chosen_later", field: "agent_id" }),
      ],
    });
    await open();
    expect(fixture.go).toHaveBeenCalledWith("/workflows/wf_copy");
    expect(fixture.toast).not.toHaveBeenCalled();
  });

  it("says after saving a file that the choices stayed behind", async () => {
    const link = { click: vi.fn(), href: "", download: "" };
    vi.stubGlobal("document", { createElement: () => link });
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:workflow");
    fixture.call.mockResolvedValue({ title: "Visits" });
    await files().save("wf_one");
    expect(fixture.call).toHaveBeenCalledWith("workflows.export", { id: "wf_one" });
    expect(link.click).toHaveBeenCalled();
    expect(fixture.toast).toHaveBeenCalledWith(expect.objectContaining({ title: "Workflow file made" }));
  });

  it("has the guidance in Hindi", () => {
    prefs.set((v) => ({ ...v, language: "hi" }));
    for (const words of [
      "Workflow file made",
      "Account and mailbox choices are left out of the file. Your workflow here is unchanged.",
      "Choose accounts before publishing",
      "Account choices do not come with an imported workflow. Choose your own in each step listed as a problem.",
    ])
      expect(t(words)).not.toBe(words);
  });
});
