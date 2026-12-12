import { Ban, CheckCircle2, CircleDashed, CircleDot, Clock, Loader2, XCircle, type LucideIcon } from "lucide-react";

// One canonical status vocabulary for the whole console. Every raw backend
// state (job status, instance state, sync state...) maps to one of these
// through normalizeStatus(), so the same word always looks the same.
// Status is told apart by icon and label first (architecture.yaml ui.rules);
// ink marks running or attention, destructive marks errors only.
export type CanonicalStatus =
  | "succeeded"
  | "running"
  | "pending"
  | "provisioning"
  | "ready"
  | "failed"
  | "cancelled"
  | "unknown";

export type StatusStyle = { label: string; icon: LucideIcon; iconClass: string; live: boolean };

export const STATUS: Record<CanonicalStatus, StatusStyle> = {
  succeeded: { label: "Succeeded", icon: CheckCircle2, iconClass: "text-ink", live: false },
  ready: { label: "Ready", icon: CircleDot, iconClass: "text-ink", live: false },
  running: { label: "Running", icon: Loader2, iconClass: "text-ink animate-spin", live: true },
  provisioning: { label: "Provisioning", icon: Loader2, iconClass: "text-ink animate-spin", live: true },
  pending: { label: "Pending", icon: Clock, iconClass: "text-ink", live: false },
  failed: { label: "Failed", icon: XCircle, iconClass: "text-destructive", live: false },
  cancelled: { label: "Cancelled", icon: Ban, iconClass: "text-ink/60", live: false },
  unknown: { label: "Unknown", icon: CircleDashed, iconClass: "text-ink/60", live: false },
};

const ALIASES: Record<string, CanonicalStatus> = {
  succeeded: "succeeded",
  success: "succeeded",
  completed: "succeeded",
  done: "succeeded",
  running: "running",
  in_progress: "running",
  syncing: "running",
  refreshing: "running",
  pending: "pending",
  queued: "pending",
  waiting: "pending",
  provisioning: "provisioning",
  creating: "provisioning",
  starting: "provisioning",
  ready: "ready",
  available: "ready",
  active: "ready",
  online: "ready",
  failed: "failed",
  error: "failed",
  errored: "failed",
  cancelled: "cancelled",
  canceled: "cancelled",
  stopped: "cancelled",
  suspended: "cancelled",
  revoked: "cancelled",
  connected: "ready",
  disconnected: "unknown",
};

export function normalizeStatus(raw: string | null | undefined): CanonicalStatus {
  if (!raw) return "unknown";
  return ALIASES[raw.trim().toLowerCase().replaceAll(" ", "_")] ?? "unknown";
}
