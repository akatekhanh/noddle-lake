import { http, unwrap } from "../client";
import type { TablePolicies } from "../types";

// Row filters and column masks (business-spec policies). Every call needs
// MANAGE on the table.

export async function getTablePolicies(fullName: string): Promise<TablePolicies> {
  return unwrap(
    await http().GET("/1.0/lake/tables/{full_name}/policies", { params: { path: { full_name: fullName } } }),
  );
}

export async function setRowFilter(fullName: string, expression: string): Promise<TablePolicies> {
  return unwrap(
    await http().PUT("/1.0/lake/tables/{full_name}/row-filter", {
      params: { path: { full_name: fullName } },
      body: { expression },
    }),
  );
}

export async function removeRowFilter(fullName: string): Promise<TablePolicies> {
  return unwrap(
    await http().DELETE("/1.0/lake/tables/{full_name}/row-filter", { params: { path: { full_name: fullName } } }),
  );
}

export async function setColumnMask(fullName: string, column: string, expression: string): Promise<TablePolicies> {
  return unwrap(
    await http().PUT("/1.0/lake/tables/{full_name}/column-masks/{column}", {
      params: { path: { full_name: fullName, column } },
      body: { expression },
    }),
  );
}

export async function removeColumnMask(fullName: string, column: string): Promise<TablePolicies> {
  return unwrap(
    await http().DELETE("/1.0/lake/tables/{full_name}/column-masks/{column}", {
      params: { path: { full_name: fullName, column } },
    }),
  );
}
