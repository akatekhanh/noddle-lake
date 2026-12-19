import { ApiError, describeError, message } from "./errors";

describe("ApiError", () => {
  it("keeps the business-spec error code and strips the code prefix", () => {
    const error = new ApiError(400, {
      error_code: "INVALID_PARAMETER_VALUE",
      message: "INVALID_PARAMETER_VALUE: the policy must be a single expression",
    });
    expect(error.code).toBe("INVALID_PARAMETER_VALUE");
    expect(error.detail).toBe("the policy must be a single expression");
    expect(error.behaviour).toBe("inline");
  });

  it("derives the code from the status when the body is empty", () => {
    expect(new ApiError(404, undefined).code).toBe("NOT_FOUND");
    expect(new ApiError(401, "").behaviour).toBe("redirect_to_login");
    expect(new ApiError(502, null).code).toBe("INTERNAL_ERROR");
  });

  it("never shows internal error details", () => {
    const { detail } = describeError(new ApiError(500, { error_code: "INTERNAL_ERROR", message: "db exploded" }));
    expect(detail).not.toContain("db exploded");
  });

  it("keeps the securables a refusal names, ignoring malformed entries", () => {
    const table = { securable_type: "table", full_name: "main.hr.salaries", privilege: "SELECT" };
    const e = new ApiError(403, { error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: no", details: [table, { full_name: 1 }] });
    expect(e.details).toEqual([table]);
    expect(new ApiError(403, { error_code: "PERMISSION_DENIED", message: "x" }).details).toEqual([]);
  });

  it("reads copy from the business spec", () => {
    expect(message("privileges_updated")).toBe("Privileges updated.");
  });
});
