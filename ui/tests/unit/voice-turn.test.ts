import { describe, expect, it } from "vitest";
import { handsFreeTurn } from "@/features/chat/voice-turn";

const mira = { id: "a", name: "Mira", hidden: false, state: "active", lead: false } as const;
const quiet = { kind: "ignore" };

describe("Hands-free speech", () => {
  it.each([
    ["PAUSE   reading!", "pause"],
    ["पढ़ना रोको।", "pause"],
    ["resume reading", "resume"],
    ["आगे पढ़ो।", "resume"],
    ["mute my microphone.", "mute"],
    ["माइक बंद करो", "mute"],
  ])("treats %s as a local control", (text, kind) => {
    expect(handsFreeTurn(text)).toEqual({ kind });
    expect(handsFreeTurn(text, [mira])).toEqual({ kind });
  });

  it("always allows microphone shutoff even if the speaker is saying the same phrase", () => {
    expect(handsFreeTurn("Mute microphone.", [mira], "Mute microphone.")).toEqual({ kind: "mute" });
  });

  it("does not turn the speaker’s own words into a new request or playback command", () => {
    expect(handsFreeTurn("Hey Mira, go.", [mira], "Say ‘hey Mira go’ to start.")).toEqual({ kind: "echo" });
    expect(handsFreeTurn("आगे पढ़ो।", undefined, "आगे पढ़ो।")).toEqual({ kind: "echo" });
    expect(handsFreeTurn("Hey Mira, go.", [mira], "Hey Mira, going home?").kind).toBe("message");
  });

  it("does not interpret mentions of controls, or yes, as a command", () => {
    for (const text of ["What does resume reading do?", "Stop work.", "Yes.", "क्या तुम आगे पढ़ोगे?"]) {
      expect(handsFreeTurn(text)).toEqual({ kind: "message", text });
      expect(handsFreeTurn(text, [mira])).toEqual(quiet);
    }
  });

  it("needs the full name of just one eligible agent under a direct greeting", () => {
    for (const text of [
      "Hey Mirabel, go.",
      "Mira, go.",
      "I said hey Mira, go.",
      "Hey Mira’s friend, go.",
      "Hey, go.",
    ])
      expect(handsFreeTurn(text, [mira])).toEqual(quiet);
    for (const other of ["MIRA", "Mira Singh"])
      expect(handsFreeTurn("Hey Mira Singh, go.", [mira, { ...mira, id: "b", name: other }])).toEqual(quiet);
    for (const changed of [{ hidden: true }, { state: "archived" as const }, { state: "paused" as const }])
      expect(handsFreeTurn("Hey Mira, go.", [{ ...mira, ...changed }])).toEqual(quiet);
    expect(handsFreeTurn("Hey Mira, go.", [])).toEqual(quiet);
    expect(handsFreeTurn("Hey Chausar, go.", [{ ...mira, name: "Chausar" }])).toEqual(quiet);
    for (const text of ["Hey Mira!", "Hey Mira. Was that the door?", "Hey Mira, look at", "Hey Mira"])
      expect(handsFreeTurn(text, [mira])).toEqual({ kind: "incomplete" });
  });

  it("binds an explicit recipient despite another name later in the text", () => {
    const team = [
      mira,
      { ...mira, id: "b", name: "माया सेन" },
      { ...mira, id: "c", name: "Chausar", lead: true },
    ];
    for (const [i, text] of [
      "hey, MIRA, ask @Chausar.",
      "सुनो माया सेन, कल क्या है?",
      "सुनो चौसर कल की सूची पढ़ो।",
    ].entries())
      expect(handsFreeTurn(text, team)).toEqual({ kind: "message", text, to: team[i] });
  });
});
