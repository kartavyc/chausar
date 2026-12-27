import { describe, expect, it } from "vitest";
import { type Step, summary, told } from "@/features/chat/steps";
import { privateStep, recentTools, toolCounts, toolName } from "@/features/chat/tool-names";

describe("recorded tool labels", () => {
  it("only accepts identifiers and never tries to infer a name from a payload", () => {
    for (const name of ["mcp.studio_1.jobs", "files.list", "MCP__a:job-detail"])
      expect(toolName(name)).toBe(name);
    for (const name of [
      "",
      "ls -a",
      "shell\nprivate",
      "https://private.example",
      "foo/bar",
      "task\u202e",
      "a".repeat(257),
    ])
      expect(toolName(name)).toBeUndefined();
    expect(told({ name: "mcp.studio.jobs", summary: "mcp.studio.jobs", title: "Look for jobs" })).toBe(
      "Look for jobs",
    );
    expect(told({ name: "files.list", title: "files.list" })).toBe("Use a tool");
  });
  it("keeps command arguments and helper instructions out of summaries during and after work", () => {
    for (const name of [
      "shell",
      "powershell",
      "bash",
      "commandExecution",
      "exec_command",
      "terminal.run",
      "provider_helper",
      "helper",
      "agents.ask",
      "Task",
      "subagent",
    ]) {
      expect(privateStep(name)).toBe(true);
      for (const state of ["running", "waiting", "done"]) {
        const step = {
          type: "tool",
          name,
          call: "1",
          title: "private title",
          summary: "private summary",
          state,
        } as Step;
        expect(summary([step])).not.toContain("private");
      }
    }
    expect(privateStep("tasks.delegate")).toBe(true);
    expect(privateStep("agents.message")).toBe(true);
    expect(privateStep("mcp.office.jobs")).toBe(false);
  });
  it("counts by exact tool and shows the waiting or current one first", () => {
    const rows = [
      { name: "mcp.A.jobs", state: "done" },
      { name: "mcp.A.jobs", state: "done" },
      { name: "mcp.a.jobs", state: "running" },
    ];
    expect([...toolCounts(rows)]).toEqual([
      ["mcp.A.jobs", 2],
      ["mcp.a.jobs", 1],
    ]);
    expect(recentTools(rows)).toEqual({ name: "mcp.a.jobs", others: 1 });
    expect(recentTools([...rows, { name: "files.list", state: "waiting" }])).toEqual({
      name: "files.list",
      others: 2,
    });
    expect(recentTools([{ name: "private value", state: "running" }])).toBeNull();
  });
});
