import { http, unwrap } from "../client";
import { isApiError } from "../errors";
import type { components } from "../schema";

// Quality monitors (business-spec quality_monitors, Phase 17): profile and
// drift monitors on a catalog table, under
// /2.1/unity-catalog/tables/{full_name}/monitor. The definition is M1; the
// metric rows a refresh writes are read from the metric tables through a SQL
// warehouse (features/quality/metrics-sql.ts), never through these calls.

type Schemas = components["schemas"];

export type QualityMonitor = Schemas["QualityMonitor"];
export type QualityMonitorDefinition = Schemas["QualityMonitorDefinition"];
export type QualityMonitorRefresh = Schemas["QualityMonitorRefresh"];
export type QualityMonitorTimeSeries = Schemas["QualityMonitorTimeSeries"];
export type QualityMonitorInferenceLog = Schemas["QualityMonitorInferenceLog"];
export type QualityMonitorCustomMetric = Schemas["QualityMonitorCustomMetric"];
export type QualityMonitorAlert = Schemas["QualityMonitorAlert"];
export type QualityMonitorSchedule = Schemas["QualityMonitorSchedule"];
export type Granularity = QualityMonitorTimeSeries["granularities"][number];
/** createQualityMonitor's body: a definition with its output schema. */
export type CreateQualityMonitor = Schemas["CreateQualityMonitor"];

const path = (fullName: string) => ({ params: { path: { full_name: fullName } } });

/** The table's monitor, or null when it has none (NOT_FOUND). READ METADATA on the table. */
export async function getQualityMonitor(fullName: string): Promise<QualityMonitor | null> {
  try {
    return unwrap(await http().GET("/2.1/unity-catalog/tables/{full_name}/monitor", path(fullName)));
  } catch (error) {
    if (isApiError(error) && error.code === "NOT_FOUND") return null;
    throw error;
  }
}

/** MANAGE on the table and CREATE TABLE on the output schema; the creator owns the monitor and its metric tables. */
export async function createQualityMonitor(fullName: string, body: CreateQualityMonitor): Promise<QualityMonitor> {
  return unwrap(await http().POST("/2.1/unity-catalog/tables/{full_name}/monitor", { ...path(fullName), body }));
}

/** Replaces the definition (the output schema stays). MANAGE on the table. */
export async function updateQualityMonitor(fullName: string, body: QualityMonitorDefinition): Promise<QualityMonitor> {
  return unwrap(await http().PUT("/2.1/unity-catalog/tables/{full_name}/monitor", { ...path(fullName), body }));
}

/** Deletes the monitor and its history; the metric tables are kept. MANAGE on the table. */
export async function deleteQualityMonitor(fullName: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/tables/{full_name}/monitor", path(fullName)));
}

/** Queues a refresh now (MANAGE); FAILED_PRECONDITION while another one is active. */
export async function runQualityMonitorRefresh(fullName: string): Promise<QualityMonitorRefresh> {
  return unwrap(await http().POST("/2.1/unity-catalog/tables/{full_name}/monitor/refreshes", path(fullName)));
}

/** The monitor's refreshes, newest first (READ METADATA). */
export async function listQualityMonitorRefreshes(fullName: string): Promise<QualityMonitorRefresh[]> {
  const data = unwrap(await http().GET("/2.1/unity-catalog/tables/{full_name}/monitor/refreshes", path(fullName)));
  return data.refreshes;
}
