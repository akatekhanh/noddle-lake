import type { Compute, ComputeKind, ComputeSize, ComputeState, EngineInfo, EngineName, Placement, RunMode } from "@/lib/api/endpoints/compute";

// Vocabulary of the compute area (business-spec compute). The engine list is
// the contract's compute.engines: listEngines returns only the engines the
// account may use, so an engine missing from it is an add-on that is not
// enabled. Kinds, run modes and tiers of a returned engine always come from
// the API; this table only describes the ones it leaves out.

export const ENGINE_NAMES: readonly EngineName[] = ["duckdb", "spark", "trino"];

export const ENGINE_LABEL: Record<EngineName, string> = { duckdb: "DuckDB", spark: "Spark", trino: "Trino" };

/** business-spec compute.engines, for engines listEngines did not return. */
export const KNOWN_ENGINES: Record<EngineName, EngineInfo> = {
  duckdb: { name: "duckdb", tier: "native", kinds: ["job_pool", "sql_warehouse"], run_modes: ["managed"], enforces_policies: true },
  spark: { name: "spark", tier: "add_on", kinds: ["job_pool"], run_modes: ["managed", "attached"], enforces_policies: false },
  trino: { name: "trino", tier: "add_on", kinds: ["sql_warehouse"], run_modes: ["managed", "attached"], enforces_policies: false },
};

export const KIND_LABEL: Record<ComputeKind, string> = { job_pool: "Job pool", sql_warehouse: "SQL warehouse" };
export const KIND_PLURAL: Record<ComputeKind, string> = { job_pool: "Job pools", sql_warehouse: "SQL warehouses" };
export const KINDS: readonly ComputeKind[] = ["job_pool", "sql_warehouse"];

export const RUN_MODE_LABEL: Record<RunMode, string> = { managed: "Managed", attached: "Attached" };
export const PLACEMENT_LABEL: Record<Placement, string> = { classic: "Classic", serverless: "Serverless" };

/** business-spec compute.sizes: one worker's limits. */
export const SIZES: readonly { name: ComputeSize; threads: number; memoryGb: number }[] = [
  { name: "2X-Small", threads: 2, memoryGb: 4 },
  { name: "X-Small", threads: 4, memoryGb: 8 },
  { name: "Small", threads: 8, memoryGb: 16 },
  { name: "Medium", threads: 16, memoryGb: 32 },
  { name: "Large", threads: 32, memoryGb: 64 },
];

export function sizeLabel(size: ComputeSize | null | undefined): string {
  const entry = SIZES.find((s) => s.name === size);
  return entry ? `${entry.name} (${entry.threads} threads, ${entry.memoryGb} GB)` : "-";
}

export const STATES: readonly ComputeState[] = ["running", "starting", "stopping", "stopped", "error"];

/** Compute state -> the kit's status vocabulary (icon + text), with the compute's own word. */
export const STATE_STYLE: Record<ComputeState, { status: string; label: string }> = {
  running: { status: "ready", label: "Running" },
  starting: { status: "provisioning", label: "Starting" },
  stopping: { status: "provisioning", label: "Stopping" },
  stopped: { status: "cancelled", label: "Stopped" },
  error: { status: "failed", label: "Error" },
};

/** A state that changes on its own soon: lists and the detail poll while one is shown. */
export function isTransitioning(compute: Compute): boolean {
  return compute.state === "starting" || compute.state === "stopping";
}

/** Attached computes follow their heartbeats and have no start or stop. */
export function canStart(compute: Compute): boolean {
  return compute.run_mode === "managed" && (compute.state === "stopped" || compute.state === "error");
}

export function canStop(compute: Compute): boolean {
  return compute.run_mode === "managed" && (compute.state === "running" || compute.state === "starting");
}

/** ADR-028 default: managed Spark and Trino are refused until their runtimes ship. */
export function managedUnavailable(engine: EngineName, mode: RunMode): boolean {
  return mode === "managed" && engine !== "duckdb";
}

export function managedUnavailableNote(engine: EngineName): string {
  return `Managed ${ENGINE_LABEL[engine]} is not available yet. Attach your own ${ENGINE_LABEL[engine]} cluster instead; it plugs into the catalog with a compute principal.`;
}

/** Serverless is DuckDB only, managed only, and never offered to hybrid accounts. */
export function serverlessAllowed(engine: EngineName, mode: RunMode, hybrid: boolean): boolean {
  return engine === "duckdb" && mode === "managed" && !hybrid;
}

export function jobsSummary(compute: Compute): string {
  return `${compute.running_jobs ?? 0} running, ${compute.queued_jobs ?? 0} queued`;
}

const LEVELS = ["CAN_USE", "CAN_MONITOR", "CAN_MANAGE", "IS_OWNER"] as const;

/** Whether the caller's level on the compute (Compute.caller_level) is at least `wanted`. */
export function holdsLevel(compute: Compute | undefined, wanted: (typeof LEVELS)[number]): boolean {
  const level = compute?.caller_level;
  return level !== null && level !== undefined && LEVELS.indexOf(level) >= LEVELS.indexOf(wanted);
}

/** Actions the caller may take: settings, start / stop (CAN_MANAGE); delete and rotate (IS_OWNER). */
export function computeAccess(compute: Compute | undefined): { canManage: boolean; isOwner: boolean } {
  return { canManage: holdsLevel(compute, "CAN_MANAGE"), isOwner: holdsLevel(compute, "IS_OWNER") };
}
