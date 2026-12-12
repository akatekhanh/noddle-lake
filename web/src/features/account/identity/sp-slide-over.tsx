"use client";

import { useState } from "react";
import { Button, ErrorBanner, Skeleton, SlideOver, StatusPill, TabPanel, Tabs, useToast } from "@/components/kit";
import { CopyValue } from "@/features/compute/detail/copy-block";
import { contract } from "@/generated/contract";
import { ruleSetName } from "@/lib/api/endpoints/identity-objects";
import { useAccountSummary } from "../queries";
import { AccountAdminChip, AccountAdminDialog, accountAdminActionLabel, holdsAccountAdmin } from "./account-admin";
import { useServicePrincipal, useSetServicePrincipalAccountAdmin, useSetServicePrincipalActive } from "./identity-queries";
import { RuleSetRoles } from "./rule-set-roles";
import { ServicePrincipalSecrets } from "./sp-secrets";

type Props = { id: string | null; onClose: () => void };

/** One service principal: application id, active state, account admin role, OAuth secrets and roles. */
export function ServicePrincipalSlideOver({ id, onClose }: Props) {
  const sp = useServicePrincipal(id);
  const account = useAccountSummary();
  const setActive = useSetServicePrincipalActive(id ?? "");
  const setAdmin = useSetServicePrincipalAccountAdmin(id ?? "");
  const [confirmingAdmin, setConfirmingAdmin] = useState(false);
  const [tab, setTab] = useState("secrets");
  const { toast } = useToast();
  const data = sp.data;
  const active = data?.active !== false;
  const admin = holdsAccountAdmin(data);
  const ruleSet = account.data && data?.applicationId ? ruleSetName.servicePrincipal(account.data.id, data.applicationId) : null;

  return (
    <SlideOver
      open={id !== null}
      onOpenChange={(open) => {
        if (!open) {
          setTab("secrets");
          onClose();
        }
      }}
      title={data?.displayName ?? "Service principal"}
      subtitle={
        data ? (
          <span className="flex flex-wrap items-center gap-1.5">
            <StatusPill status={active ? "active" : "suspended"} label={active ? "Active" : "Deactivated"} />
            <AccountAdminChip identity={data} />
          </span>
        ) : undefined
      }
      actions={
        data ? (
          <>
            <Button size="sm" variant="ghost" onClick={() => setConfirmingAdmin(true)}>
              {accountAdminActionLabel(admin)}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              loading={setActive.isPending}
              onClick={() =>
                setActive.mutate(!active, {
                  onSuccess: () => toast({ title: `${data.displayName} ${active ? "deactivated; its tokens are refused" : "reactivated"}.` }),
                })
              }
            >
              {active ? "Deactivate" : "Reactivate"}
            </Button>
          </>
        ) : null
      }
      expandable
    >
      {sp.isError ? (
        <ErrorBanner error={sp.error} onRetry={() => void sp.refetch()} />
      ) : !data ? (
        <Skeleton className="h-40 w-full" />
      ) : (
        <div className="flex flex-col gap-4">
          <dl className="grid grid-cols-[max-content_1fr] items-center gap-x-4 gap-y-1.5">
            <CopyValue label="Application id" value={data.applicationId ?? "-"} />
          </dl>
          {setActive.error ? <ErrorBanner error={setActive.error} /> : null}
          <Tabs
            aria-label="Service principal sections"
            value={tab}
            onValueChange={setTab}
            items={[
              { value: "secrets", label: "Secrets" },
              { value: "roles", label: "Roles" },
            ]}
          >
            <TabPanel value="secrets">
              <ServicePrincipalSecrets sp={data} />
            </TabPanel>
            <TabPanel value="roles">
              <RuleSetRoles name={ruleSet} roles={contract.identityRoles.servicePrincipal} subject={`service principal ${data.displayName}`} />
            </TabPanel>
          </Tabs>
        </div>
      )}
      <AccountAdminDialog
        target={confirmingAdmin && data ? { kind: "service principal", name: data.displayName ?? "", admin } : null}
        onClose={() => {
          setConfirmingAdmin(false);
          setAdmin.reset();
        }}
        pending={setAdmin.isPending}
        error={setAdmin.error}
        onConfirm={() =>
          setAdmin.mutate(!admin, {
            onSuccess: (sp) => {
              toast({ title: `${sp.displayName ?? data?.displayName} ${admin ? "is no longer an account admin" : "is now an account admin"}.` });
              setConfirmingAdmin(false);
            },
          })
        }
      />
    </SlideOver>
  );
}
