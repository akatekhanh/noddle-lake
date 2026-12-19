"use client";

import { KeyRound } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, Skeleton } from "@/components/kit";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import type { Compute } from "@/lib/api/endpoints/compute";
import { ENGINE_LABEL } from "../model";
import { useConnection } from "../queries";
import { CopyBlock, CopyValue } from "./copy-block";
import { configBlocks } from "./engine-config";
import { RotateSecretDialog } from "./rotate-secret-dialog";

/**
 * How an attached compute plugs into the catalog (getComputeConnection,
 * CAN_MANAGE): its principal, client id, the UC and Iceberg REST URLs, the
 * catalogs it can reach, and engine settings to paste. The secret is never
 * part of it; the owner rotates one and sees it once.
 */
export function ConnectionTab({ compute, isOwner }: { compute: Compute; isOwner: boolean }) {
  const connection = useConnection(compute.id, true);
  const [rotating, setRotating] = useState(false);
  if (connection.error && !connection.data) {
    return <QueryFailure error={connection.error} onRetry={() => void connection.refetch()} what="connection" privilege="CAN_MANAGE" securable="this compute" />;
  }
  const data = connection.data;
  if (!data) return <Skeleton className="h-40 w-full" />;
  const engine = ENGINE_LABEL[data.engine];
  return (
    <div className="flex flex-col gap-4">
      <Card
        title="Catalog connection"
        description={`Your ${engine} cluster calls these endpoints with the compute principal's credentials; we never connect to it.`}
        actions={
          isOwner ? (
            <Button size="sm" icon={KeyRound} onClick={() => setRotating(true)}>
              Rotate secret
            </Button>
          ) : null
        }
      >
        <dl className="grid grid-cols-1 items-center gap-x-6 gap-y-2 sm:grid-cols-[max-content_1fr]">
          <CopyValue label="Principal" value={data.principal} />
          <CopyValue label="Client id" value={data.client_id} />
          <CopyValue label="Unity Catalog URL" value={data.uc_url} />
          <CopyValue label="Iceberg REST URL" value={data.iceberg_rest_url} />
          <dt className="text-xs text-muted">Catalogs</dt>
          <dd className="flex flex-wrap gap-1">
            {data.catalogs.length > 0 ? (
              data.catalogs.map((catalog) => (
                <Chip key={catalog} tone="outline" mono>
                  {catalog}
                </Chip>
              ))
            ) : (
              <span className="text-xs text-muted">None yet - grant the principal USE CATALOG on a catalog bound to this workspace.</span>
            )}
          </dd>
        </dl>
        <p className="mt-3 text-xs text-muted">
          {isOwner
            ? "No secret is shown here. Rotate one to get a new client secret, shown once; the previous secret stops working."
            : "No secret is shown here; the compute's owner rotates its secret."}{" "}
          {engine} does not enforce row filters or column masks, so tables with them are read through their marts.
        </p>
      </Card>
      <Card title={`${engine} settings`} description="The secret appears as a placeholder; replace it with the one you rotated.">
        <div className="flex flex-col gap-4">
          {configBlocks(data).map((block) => (
            <CopyBlock key={block.label} label={block.label} caption={block.caption} text={block.text} />
          ))}
        </div>
      </Card>
      <RotateSecretDialog compute={compute} open={rotating} onOpenChange={setRotating} />
    </div>
  );
}
