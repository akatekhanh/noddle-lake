import { DEFAULT_TASK, emptyDraft, parameterValueError, removeTask, toSettings, upsertTask, validateDraft, validateTask } from "./draft";
import { makeTrigger } from "../model";

const task = (key: string, depends_on: string[] = []) => ({ ...DEFAULT_TASK, key, sql: "SELECT 1", depends_on });

describe("validateTask", () => {
  it("flags a dependency that closes a cycle", () => {
    const others = [task("a", ["b"]), task("c")];
    expect(validateTask(task("b", ["a"]), others).depends_on).toBe("This creates a cycle: b -> a -> b.");
    expect(validateTask(task("b", ["c"]), others)).toEqual({});
  });

  it("checks the key and the kind's required fields", () => {
    expect(validateTask({ ...task("Bad Key"), sql: "" }, [])).toMatchObject({ key: expect.any(String), sql: "Enter the SQL this task runs." });
    expect(validateTask({ ...task("m"), kind: "mart_refresh" }, []).target).toBe("Pick what this task refreshes or runs.");
    expect(validateTask(task("a"), [task("a")]).key).toBe("Another task is already called a.");
  });
});

describe("draft edits", () => {
  it("renames a task in every depends_on and drops removed tasks from them", () => {
    const tasks = [task("a"), task("b", ["a"])];
    expect(upsertTask(tasks, "a", task("load"))[1]!.depends_on).toEqual(["load"]);
    expect(removeTask(tasks, "a")).toEqual([task("b")]);
  });
});

describe("validateDraft and toSettings", () => {
  it("blocks saving an empty or invalid draft", () => {
    const errors = validateDraft({ ...emptyDraft(), trigger: makeTrigger("cron", { cron: "nope" }), parameters: [{ name: "1x", type: "long", default: null }] });
    expect(errors.name).toBe("Name the workflow.");
    expect(errors.tasks).toEqual(["Add at least one task."]);
    expect(errors.trigger).toBeDefined();
    expect(errors.parameters?.[0]).toMatch(/^Name:/);
  });

  it("checks typed parameter values", () => {
    expect(parameterValueError("long", "12")).toBeNull();
    expect(parameterValueError("long", "1.5")).toBe("A whole number.");
    expect(parameterValueError("double", "1.5e3")).toBeNull();
    expect(parameterValueError("boolean", "yes")).toBe("true or false.");
    expect(parameterValueError("date", "2026-12-01")).toBeNull();
    expect(parameterValueError("timestamp", "2026-12-01")).not.toBeNull();
  });

  it("builds the request body, sending run_as only when allowed", () => {
    const draft = { ...emptyDraft(), name: " nightly ", run_as: "etl-bot", tasks: [task("a")], parameters: [{ name: "day", type: "date" as const, default: "" }] };
    expect(validateDraft(draft)).toEqual({});
    const body = toSettings(draft, false);
    expect(body).toMatchObject({ name: "nightly", description: null, max_concurrent_runs: 1, parameters: [{ name: "day", type: "date", default: null }] });
    expect(body).not.toHaveProperty("run_as");
    expect(toSettings(draft, true).run_as).toBe("etl-bot");
    expect(body.tasks[0]).toEqual({ key: "a", kind: "sql", sql: "SELECT 1", depends_on: [], run_if: "all_succeeded", compute_id: null, max_retries: 0, retry_delay_seconds: 60, timeout_seconds: 0 });
  });
});
