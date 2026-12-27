import { expect, it } from "vitest";
import { pinData } from "@/features/dashboards/pin-data";
import { readChart, nativeChart } from "@/features/chat/chart-data";
it("keeps display units, quoted labels and multiple series as typed values", () => {
  const chart = readChart(
    "chart",
    'type: line\ntitle: Orders\nunit: items\nRegion,Started,Done\n"East, South",3,1\n"Shop ""A""",4,3',
  );
  expect(chart?.title).toBe("Orders");
  expect(chart?.unit).toBe("items");
  expect(nativeChart(chart!).data).toEqual([
    { Region: "East, South", n0: 3, n1: 1 },
    { Region: 'Shop "A"', n0: 4, n1: 3 },
  ]);
});
it("does not coerce, invent or silently trim data", () => {
  for (const body of [
    "a,b\na,",
    "a,b\na,NaN",
    "a,b\na,1e-400",
    "a,b\na,1e309",
    "a,b\na,1,1",
    "a,a\na,1",
    "a,b\nJavaScript,=1+2",
    'a,b\n"broken,5',
    "a,b\na,5kg",
    "prototype,y\nb,0",
    "type: fuel\nname,cash\na,1",
    "a,b\n" + "A,12\n".repeat(367),
  ])
    expect(readChart("bar", body)).toBeNull();
  expect(readChart("pie", "Source,n\nA,-2")).toBeNull();
  expect(readChart("gauge", "Count,Limit\n10,0")).toBeNull();
  expect(readChart("gantt", "Start,End\nA,1")).toBeNull();
  expect(readChart("radar", "Step,Value\nA,3")).toBeNull();
  expect(readChart("area", "stacked: true\nTeam,Hours\nA,-2")).toBeNull();
  expect(readChart("bar", "Team,Hours\nA,-2")?.rows).toHaveLength(1);
});

it("reconstructs the visible data and orientation without interpreting table values as commands", () => {
  const spec = {
    type: "table",
    columns: [
      { key: "c0", label: "Place" },
      { key: "c1", label: "Hours" },
    ],
    rows: [{ c0: "West, East", c1: "1.30" }],
    plot: { kind: "bar", title: "Delivery", horizontal: true, stacked: false, unit: "hours" },
  };
  const original = readChart(
    "bar",
    'title: Delivery\nhorizontal: true\nunit: hours\nPlace,Hours\n"West, East",1.30',
  );
  expect(pinData(spec)?.chart).toEqual(original);
  expect(pinData(spec)?.view.type).toBe("table");
  expect(pinData({ ...spec, plot: { ...spec.plot, horizontal: false } })?.view.type).toBe("chart");
  expect(pinData({ ...spec, rows: [{ c0: "a", c1: { press: "send" } }] })).toBeNull();
  expect(pinData({ ...spec, rows: [{ c0: "A", c1: "NaN" }] })).toBeNull();
  expect(pinData({ ...spec, plot: { ...spec.plot, kind: "html" } })).toBeNull();
});
