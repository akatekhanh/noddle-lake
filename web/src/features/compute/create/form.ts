import type { ComputeKind, ComputeSize, CreateCompute, EngineInfo, EngineName, Placement, RunMode } from "@/lib/api/endpoints/compute";
import { managedUnavailable, serverlessAllowed } from "../model";

// The create-compute form as plain data: defaults per engine, validation
// and the request body. The rules mirror business-spec compute so the form
// never sends what the server would refuse for a reason it can see.

export type ComputeForm = {
  name: string;
  engine: EngineName;
  kind: ComputeKind;
  runMode: RunMode;
  placement: Placement;
  size: ComputeSize;
  maxWorkers: string;
  autoStop: string;
};

export const INITIAL_FORM: ComputeForm = {
  name: "",
  engine: "duckdb",
  kind: "job_pool",
  runMode: "managed",
  placement: "classic",
  size: "X-Small",
  maxWorkers: "1",
  autoStop: "30",
};

/** Picking an engine: its first kind, and attached where managed is not available (ADR-028). */
export function withEngine(form: ComputeForm, engine: EngineInfo): ComputeForm {
  const kind = engine.kinds.includes(form.kind) ? form.kind : (engine.kinds[0] ?? form.kind);
  const usable = engine.run_modes.filter((mode) => !managedUnavailable(engine.name, mode));
  const runMode = usable.includes(form.runMode) ? form.runMode : (usable[0] ?? engine.run_modes[0] ?? "managed");
  return { ...form, engine: engine.name, kind, runMode, placement: "classic" };
}

export type FormErrors = Partial<Record<"name" | "runMode" | "maxWorkers" | "autoStop", string>>;

function wholeNumber(raw: string, min: number): boolean {
  return /^\d+$/.test(raw.trim()) && Number(raw) >= min;
}

export function validate(form: ComputeForm): FormErrors {
  const errors: FormErrors = {};
  if (form.name.trim() === "") errors.name = "Enter a name.";
  if (managedUnavailable(form.engine, form.runMode)) errors.runMode = "Pick attached: managed is not available for this engine yet.";
  if (form.runMode === "managed") {
    if (!wholeNumber(form.maxWorkers, 1)) errors.maxWorkers = "A whole number, 1 or more.";
    if (!wholeNumber(form.autoStop, 0)) errors.autoStop = "A whole number of minutes; 0 never stops.";
  }
  return errors;
}

/** The createCompute body; an attached compute carries no size, workers or auto-stop. */
export function toBody(form: ComputeForm, hybrid: boolean): CreateCompute {
  const base: CreateCompute = { name: form.name.trim(), engine: form.engine, kind: form.kind, run_mode: form.runMode };
  if (form.runMode === "attached") return base;
  const placement = serverlessAllowed(form.engine, form.runMode, hybrid) ? form.placement : "classic";
  return { ...base, placement, size: form.size, max_workers: Number(form.maxWorkers), auto_stop_minutes: Number(form.autoStop) };
}
