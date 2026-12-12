import { dagIssues, defaultRepairSelection, describeIssue, downstreamOf, findCycle, layers, repairPlan, topologicalOrder } from "./dag";

// extract -> clean -> (report, publish); publish -> notify
const TASKS = [
  { key: "extract" },
  { key: "clean", depends_on: ["extract"] },
  { key: "report", depends_on: ["clean"] },
  { key: "publish", depends_on: ["clean"] },
  { key: "notify", depends_on: ["publish"] },
];

describe("findCycle", () => {
  it("returns null for a DAG", () => {
    expect(findCycle(TASKS)).toBeNull();
  });

  it("returns the closed path of a cycle", () => {
    const cyclic = [...TASKS.slice(0, 4), { key: "extract2" }].map((t) => (t.key === "extract" ? { key: "extract", depends_on: ["report"] } : t));
    expect(findCycle(cyclic)).toEqual(["extract", "report", "clean", "extract"]);
  });

  it("ignores unknown dependencies", () => {
    expect(findCycle([{ key: "a", depends_on: ["ghost"] }])).toBeNull();
  });
});

describe("dagIssues", () => {
  it("reports duplicates, self and unknown dependencies, and cycles", () => {
    const issues = dagIssues([
      { key: "a", depends_on: ["b"] },
      { key: "b", depends_on: ["a"] },
      { key: "c", depends_on: ["c", "ghost"] },
      { key: "c" },
    ]);
    expect(issues.map((i) => i.kind)).toEqual(["duplicate_key", "self_dependency", "unknown_dependency", "cycle"]);
    expect(describeIssue(issues.at(-1)!)).toBe("These tasks depend on each other in a cycle: a -> b -> a.");
  });

  it("is empty for a valid workflow", () => {
    expect(dagIssues(TASKS)).toEqual([]);
  });
});

describe("layers", () => {
  it("puts a task one layer right of its deepest dependency", () => {
    expect(layers(TASKS)).toEqual([["extract"], ["clean"], ["report", "publish"], ["notify"]]);
    expect(layers([{ key: "a" }, { key: "b", depends_on: ["a"] }, { key: "c", depends_on: ["a", "b"] }])).toEqual([["a"], ["b"], ["c"]]);
  });

  it("still renders a cyclic draft, the cycle in a last layer", () => {
    const result = layers([{ key: "root" }, { key: "x", depends_on: ["y"] }, { key: "y", depends_on: ["x"] }]);
    expect(result.flat().sort()).toEqual(["root", "x", "y"]);
    expect(result.at(-1)?.sort()).toEqual(["x", "y"]);
  });
});

// covers("AC-WF-01")
describe("repair selection", () => {
  it("re-runs the picked tasks and everything downstream, in dependency order", () => {
    expect([...downstreamOf(TASKS, ["publish"])].sort()).toEqual(["notify", "publish"]);
    expect(repairPlan(TASKS, ["clean"])).toEqual({
      selected: ["clean"],
      downstream: ["report", "publish", "notify"],
      rerun: ["clean", "report", "publish", "notify"],
    });
    expect(repairPlan(TASKS, ["report", "publish"]).rerun).toEqual(["report", "publish", "notify"]);
  });

  it("picks the failed and cancelled tasks by default", () => {
    const runs = [
      { task_key: "extract", state: "succeeded" },
      { task_key: "clean", state: "failed" },
      { task_key: "report", state: "cancelled" },
      { task_key: "publish", state: "skipped" },
    ];
    expect(defaultRepairSelection(runs)).toEqual(["clean", "report"]);
    expect(repairPlan(TASKS, defaultRepairSelection(runs)).rerun).toEqual(["clean", "report", "publish", "notify"]);
  });

  it("orders tasks topologically", () => {
    expect(topologicalOrder([...TASKS].reverse())).toEqual(["extract", "clean", "publish", "report", "notify"]);
  });
});
