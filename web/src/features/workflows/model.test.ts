import { abilities, callerLevel, canRepair, triggerSummary, makeTrigger } from "./model";

// covers("AC-WF-03")
describe("workflow abilities", () => {
  it("lets CAN_MANAGE_RUN run and cancel but not edit, change run-as or delete", () => {
    expect(abilities("CAN_MANAGE_RUN")).toEqual({ run: true, edit: false, managePermissions: false, changeRunAs: false, remove: false });
    expect(abilities("CAN_VIEW")).toEqual({ run: false, edit: false, managePermissions: false, changeRunAs: false, remove: false });
    expect(abilities("CAN_MANAGE")).toEqual({ run: true, edit: true, managePermissions: true, changeRunAs: false, remove: false });
    expect(abilities("IS_OWNER")).toEqual({ run: true, edit: true, managePermissions: true, changeRunAs: true, remove: true });
  });

  it("reads caller_level, else derives it from ownership and workspace admin", () => {
    expect(callerLevel({ owner: "ann", caller_level: "CAN_VIEW" }, "ann")).toBe("CAN_VIEW");
    expect(callerLevel({ owner: "ann" }, "ann")).toBe("IS_OWNER");
    expect(callerLevel({ owner: "ann" }, "bob", "WORKSPACE_ADMIN")).toBe("CAN_MANAGE");
    expect(callerLevel({ owner: "ann", caller_level: null }, "bob", "MEMBER")).toBeNull();
  });
});

describe("run helpers", () => {
  it("repairs only finished runs with a failed or cancelled task", () => {
    const base = { run_id: "r", workflow_id: "w", trigger: "manual" as const, attempt: 1, created_at: 0 };
    expect(canRepair({ ...base, state: "failed", tasks: [{ task_key: "a", state: "failed", attempt: 1 }] })).toBe(true);
    expect(canRepair({ ...base, state: "running", tasks: [{ task_key: "a", state: "failed", attempt: 1 }] })).toBe(false);
    expect(canRepair({ ...base, state: "succeeded", tasks: [{ task_key: "a", state: "succeeded", attempt: 1 }] })).toBe(false);
  });

  it("summarises triggers", () => {
    expect(triggerSummary(makeTrigger("manual"))).toBe("Manual");
    expect(triggerSummary(makeTrigger("cron", { cron: "0 6 * * *", timezone: "UTC" }))).toBe("At 06:00, every day (UTC)");
    expect(triggerSummary(makeTrigger("table_update", { tables: ["lake.sales.orders"] }))).toBe("When lake.sales.orders changes");
  });
});
