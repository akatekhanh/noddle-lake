"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, EmptyState, ErrorBanner, Skeleton } from "@/components/kit";
import { KIND_LABEL, kindText } from "@/features/tenancy/labels";
import type { DataPlaneRegistration, DeploymentMode } from "@/lib/api/types";
import { useDataPlaneRegistrations } from "../../queries";
import { AddAgentDialog } from "./add-agent-dialog";
import { RegisterDataPlaneDialog } from "./register-data-plane-dialog";
import { RegisteredAgentsTable } from "./registered-agents-table";
import { RevokeAgentDialog } from "./revoke-agent-dialog";

/**
 * The account's data planes and their registered agents
 * (listDataPlaneRegistrations). Customer data planes are registered here in
 * hybrid accounts; managed ones are the platform's, shown read-only.
 */
export function RegistrationsSection({ mode }: { mode: DeploymentMode | undefined }) {
  const planes = useDataPlaneRegistrations();
  const [registering, setRegistering] = useState(false);
  const [adding, setAdding] = useState<DataPlaneRegistration | null>(null);
  const [revoking, setRevoking] = useState<{ plane: DataPlaneRegistration; identity: string } | null>(null);
  const hybrid = mode === "hybrid";

  return (
    <section aria-labelledby="registrations-heading" className="flex flex-col gap-3 pt-6">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 id="registrations-heading" className="text-sm font-semibold text-ink">
            Registered data planes
          </h2>
          <p className="text-xs text-muted">
            Only registered agents may connect; each serves exactly one data plane, and a workspace&apos;s jobs run only on its own.
          </p>
        </div>
        {hybrid ? (
          <Button variant="primary" icon={Plus} onClick={() => setRegistering(true)}>
            Register data plane
          </Button>
        ) : null}
      </div>
      {planes.isPending ? <Skeleton className="h-24 w-full" /> : null}
      {planes.error ? <ErrorBanner error={planes.error} onRetry={() => void planes.refetch()} /> : null}
      {planes.data?.length === 0 ? (
        <Card>
          <EmptyState
            kind="no-data"
            title="No data plane registered"
            description={hybrid ? "Register the data plane you run in your cloud account, with its first agent identity." : "The platform assigns this account's data plane."}
          />
        </Card>
      ) : null}
      {(planes.data ?? []).map((plane) => (
        <Card
          key={plane.id}
          title={
            <span className="flex items-center gap-2">
              {plane.name}
              <Chip tone="outline">{KIND_LABEL[plane.kind]}</Chip>
            </span>
          }
          description={
            <>
              {kindText(plane.kind)}
              {plane.gateway_url || plane.ai_gateway_url ? (
                <span className="mt-0.5 block font-mono break-all">
                  {[plane.gateway_url ? `Query gateway ${plane.gateway_url}` : null, plane.ai_gateway_url ? `AI gateway ${plane.ai_gateway_url}` : null].filter(Boolean).join(" · ")}
                </span>
              ) : null}
            </>
          }
          actions={
            plane.kind === "customer" ? (
              <Button size="sm" icon={Plus} aria-label={`Add agent to ${plane.name}`} onClick={() => setAdding(plane)}>
                Add agent
              </Button>
            ) : null
          }
          flush
        >
          <RegisteredAgentsTable
            plane={plane.name}
            agents={plane.agents}
            now={planes.dataUpdatedAt}
            onRevoke={plane.kind === "customer" ? (identity) => setRevoking({ plane, identity }) : undefined}
          />
        </Card>
      ))}
      {!hybrid && mode ? <p className="text-xs text-muted">Customer data planes are for hybrid accounts; this account&apos;s workspaces run where the platform placed them.</p> : null}
      <RegisterDataPlaneDialog open={registering} onOpenChange={setRegistering} />
      <AddAgentDialog plane={adding} onClose={() => setAdding(null)} />
      <RevokeAgentDialog target={revoking} onClose={() => setRevoking(null)} />
    </section>
  );
}
