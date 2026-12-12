import { KNOWN_ENGINES } from "../model";
import { INITIAL_FORM, toBody, validate, withEngine } from "./form";

describe("create compute form", () => {
  it("switches to attached for Spark and Trino and to the engine's only kind", () => {
    const spark = withEngine(INITIAL_FORM, KNOWN_ENGINES.spark);
    expect(spark).toMatchObject({ engine: "spark", kind: "job_pool", runMode: "attached" });
    const trino = withEngine({ ...INITIAL_FORM, kind: "job_pool" }, KNOWN_ENGINES.trino);
    expect(trino).toMatchObject({ engine: "trino", kind: "sql_warehouse", runMode: "attached" });
    expect(withEngine(trino, KNOWN_ENGINES.duckdb)).toMatchObject({ kind: "sql_warehouse", runMode: "managed" });
  });

  it("refuses managed add-on engines and bad numbers", () => {
    expect(validate({ ...INITIAL_FORM, name: "x", engine: "spark", runMode: "managed" }).runMode).toBeDefined();
    expect(validate({ ...INITIAL_FORM, name: "x", maxWorkers: "0", autoStop: "-1" })).toMatchObject({ maxWorkers: expect.any(String), autoStop: expect.any(String) });
    expect(validate({ ...INITIAL_FORM, name: "x" })).toEqual({});
  });

  it("never sends serverless for hybrid accounts or managed fields for attached computes", () => {
    expect(toBody({ ...INITIAL_FORM, name: "x", placement: "serverless" }, true).placement).toBe("classic");
    expect(toBody({ ...INITIAL_FORM, name: "x", placement: "serverless" }, false).placement).toBe("serverless");
    expect(toBody({ ...INITIAL_FORM, name: "x", engine: "spark", runMode: "attached" }, false)).toEqual({
      name: "x",
      engine: "spark",
      kind: "job_pool",
      run_mode: "attached",
    });
  });
});
