import { Chip, StatusPill } from "@/components/kit";
import type { ServingLevel, ServingState, VectorIndex, VectorSearchEndpoint } from "@/lib/api/endpoints/ai";
import { STATE_STYLE } from "../serving/model";

export function ServingStatePill({ state, size }: { state: ServingState; size?: "sm" | "md" }) {
  const style = STATE_STYLE[state];
  return <StatusPill status={style.status} label={style.label} size={size} />;
}

const VECTOR_ENDPOINT: Record<VectorSearchEndpoint["state"], { status: string; label: string }> = {
  PROVISIONING: { status: "provisioning", label: "Provisioning" },
  ONLINE: { status: "ready", label: "Online" },
  OFFLINE: { status: "cancelled", label: "Offline" },
};

export function VectorEndpointStatePill({ state, size }: { state: VectorSearchEndpoint["state"]; size?: "sm" | "md" }) {
  const style = VECTOR_ENDPOINT[state];
  return <StatusPill status={style.status} label={style.label} size={size} />;
}

const INDEX: Record<VectorIndex["status"], { status: string; label: string }> = {
  PROVISIONING: { status: "provisioning", label: "Provisioning" },
  ONLINE: { status: "ready", label: "Online" },
  SYNCING: { status: "running", label: "Syncing" },
  FAILED: { status: "failed", label: "Failed" },
};

export function IndexStatusPill({ status, size }: { status: VectorIndex["status"]; size?: "sm" | "md" }) {
  const style = INDEX[status];
  return <StatusPill status={style.status} label={style.label} size={size} />;
}

/** The caller's level on an object, or a dash. */
export function LevelChip({ level }: { level: ServingLevel | VectorSearchEndpoint["caller_level"] | null | undefined }) {
  return level ? (
    <Chip tone="outline" mono>
      {level}
    </Chip>
  ) : (
    <span className="text-muted">-</span>
  );
}
