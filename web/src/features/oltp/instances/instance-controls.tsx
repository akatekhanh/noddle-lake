"use client";

import { Play, Plug, Square } from "lucide-react";
import { useState } from "react";
import { Button, ConfirmDialog, Dialog, ErrorBanner, Field, Select, useToast } from "@/components/kit";
import { instanceCapacity, INSTANCE_CAPACITIES, isInstanceStopped, type InstanceCapacity } from "@/lib/api/endpoints/oltp";
import type { DatabaseInstance } from "@/lib/api/types";
import { isInstanceTransitioning, useCanManageInstance, useSetInstanceState } from "../queries";
import { ConnectDialog } from "./connect-dialog";

const KEEP = "__keep__";

const CAPACITY_LABEL: Record<InstanceCapacity, string> = {
  CU_1: "CU_1 - smallest",
  CU_2: "CU_2",
  CU_4: "CU_4",
  CU_8: "CU_8 - largest",
};

function StartDialog({ instance, open, onOpenChange }: { instance: DatabaseInstance; open: boolean; onOpenChange: (open: boolean) => void }) {
  const [capacity, setCapacity] = useState(KEEP);
  const start = useSetInstanceState(instance.name);
  const { toast } = useToast();
  const current = instanceCapacity(instance);
  const close = (next: boolean) => {
    if (!next) {
      setCapacity(KEEP);
      start.reset();
    }
    onOpenChange(next);
  };
  const submit = () =>
    start.mutate(
      { state: "running", ...(capacity === KEEP ? {} : { capacity: capacity as InstanceCapacity }) },
      {
        onSuccess: () => {
          toast({ title: `Instance ${instance.name} is starting.` });
          close(false);
        },
      },
    );
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Start instance"
      description="The instance accepts connections again and its synced tables catch up. You may resize it as it starts."
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={start.isPending} onClick={submit}>
            Start
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field id="start-capacity" label="Capacity" hint="Compute units for the Postgres server; data is kept either way.">
          <Select
            id="start-capacity"
            aria-label="Capacity"
            value={capacity}
            onValueChange={setCapacity}
            options={[
              { value: KEEP, label: current ? `Keep ${current}` : "Keep the current capacity" },
              ...INSTANCE_CAPACITIES.map((c) => ({ value: c, label: CAPACITY_LABEL[c] })),
            ]}
          />
        </Field>
        {start.error ? <ErrorBanner error={start.error} /> : null}
      </div>
    </Dialog>
  );
}

function StopDialog({ instance, open, onOpenChange }: { instance: DatabaseInstance; open: boolean; onOpenChange: (open: boolean) => void }) {
  const stop = useSetInstanceState(instance.name);
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) stop.reset();
        onOpenChange(next);
      }}
      title="Stop instance"
      tone="default"
      description={
        <>
          Instance <span className="font-medium text-ink">{instance.name}</span> keeps its data but refuses connections until it is started
          again. Synced tables and change feeds wait.
        </>
      }
      confirmLabel="Stop instance"
      pending={stop.isPending}
      error={stop.error}
      onConfirm={() =>
        stop.mutate(
          { state: "stopped" },
          {
            onSuccess: () => {
              toast({ title: `Instance ${instance.name} stopped.` });
              onOpenChange(false);
            },
          },
        )
      }
    />
  );
}

/** Connect (CAN_USE), and stop / start (CAN_MANAGE) for an available instance. */
export function InstanceControls({ instance }: { instance: DatabaseInstance }) {
  const canManage = useCanManageInstance(instance);
  const [dialog, setDialog] = useState<"start" | "stop" | "connect" | null>(null);
  const stopped = isInstanceStopped(instance);
  // Provisioning, stopping or starting: no connection and no stop / start until it settles.
  const provisioning = instance.state === "PROVISIONING" || isInstanceTransitioning(instance);
  const manageHint = canManage === false ? "Stopping and starting need CAN_MANAGE on the instance." : undefined;
  const set = (next: typeof dialog) => (open: boolean) => setDialog(open ? next : null);

  return (
    <div className="mb-4 flex flex-wrap items-center gap-2">
      <Button
        variant="primary"
        icon={Plug}
        disabled={stopped || provisioning}
        title={stopped ? "Start the instance to connect" : undefined}
        onClick={() => setDialog("connect")}
      >
        Connect
      </Button>
      {stopped ? (
        <Button icon={Play} disabled={canManage === false} title={manageHint} onClick={() => setDialog("start")}>
          Start
        </Button>
      ) : (
        <Button icon={Square} disabled={canManage === false || provisioning} title={manageHint} onClick={() => setDialog("stop")}>
          Stop
        </Button>
      )}
      {manageHint ? <span className="text-xs text-muted">{manageHint}</span> : null}
      <StartDialog instance={instance} open={dialog === "start"} onOpenChange={set("start")} />
      <StopDialog instance={instance} open={dialog === "stop"} onOpenChange={set("stop")} />
      <ConnectDialog instance={instance} open={dialog === "connect"} onOpenChange={set("connect")} />
    </div>
  );
}
