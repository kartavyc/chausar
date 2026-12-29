/**
 * The heading of Home in each state, and a day as the engine says it shown in Hindi. The heading
 * counts what stands below it, so it never says "nothing" above something late or set aside.
 */
import { describe, expect, it } from "vitest";
import { headline } from "@/features/home/headline";
import { hindiDay, makeSaid } from "@/i18n/said-match";

const none = { needs: 0, yours: 0, next: 0, aside: 0 };

describe("the heading of Home", () => {
  it("waits while it is not known", () => {
    expect(headline(null, false)).toBeNull();
  });
  it("avoids an all-clear when a returning reader has no visible items", () => {
    expect(headline(none, false)).toBe("Today’s work");
    expect(headline(none, false, true)).toBe("Pick up where you left off");
  });
  it("asks where to start in an empty workspace", () => {
    expect(headline(none, true)).toBe("What should we start with?");
  });
  it("says what needs the person when that is all there is", () => {
    expect(headline({ ...none, needs: 1 }, false)).toBe("One thing needs you");
    expect(headline({ ...none, needs: 1, yours: 1 }, true)).toBe("2 things need you");
  });
  it("counts what is late, due or set aside with the rest", () => {
    expect(headline({ ...none, next: 1 }, false)).toBe("One thing for today");
    expect(headline({ ...none, next: 2, aside: 1 }, false)).toBe("3 things for today");
    expect(headline({ needs: 1, yours: 1, next: 3, aside: 1 }, false)).toBe("6 things for today");
  });
});

describe("a day the engine wrote", () => {
  it("is said in Hindi, and nothing else in a value is", () => {
    expect(hindiDay("14 November")).toBe("14 नवंबर");
    expect(hindiDay("3 January 2027")).toBe("3 जनवरी 2027");
    expect(hindiDay("November")).toBe("November");
    expect(hindiDay("14 November, pay now")).toBe("14 November, pay now");
    const said = makeSaid({
      "Due on {due}. A promise kept on time is what people remember.": "{due} तक करना है।",
    });
    expect(said("Due on 17 December. A promise kept on time is what people remember.")).toBe(
      "17 दिसंबर तक करना है।",
    );
  });
});
