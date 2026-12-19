"use client";

import { Plus, Users } from "lucide-react";
import { useState } from "react";
import { Button, PageBody, PageHeader, TabPanel, Tabs } from "@/components/kit";
import { useListShortcuts } from "@/components/patterns";
import { useGroups } from "@/lib/api/queries";
import { useUrlState } from "@/lib/url-state";
import { CreateGroupDialog } from "./create-group-dialog";
import { CreateServicePrincipalDialog } from "./create-service-principal-dialog";
import { CreateUserDialog } from "./create-user-dialog";
import { GroupsTab } from "./groups-tab";
import { useServicePrincipals, useUsers } from "./identity-queries";
import { ServicePrincipalsTab } from "./service-principals-tab";
import { UsersTab } from "./users-tab";

const TABS = [
  { value: "users", label: "Users" },
  { value: "service-principals", label: "Service principals" },
  { value: "groups", label: "Groups" },
] as const;

type Tab = (typeof TABS)[number]["value"];

const CREATE: Record<Tab, string> = { users: "Add user", "service-principals": "Create service principal", groups: "Create group" };

/**
 * /account/identity: the account's users, service principals and groups
 * (?tab=, default users). Service principals and groups open in a
 * slide-over (?drawer=<id>) with secrets, members and roles.
 */
export function IdentityPage() {
  const { get, patch } = useUrlState();
  const raw = get("tab");
  const tab: Tab = TABS.find((t) => t.value === raw)?.value ?? "users";
  const [creating, setCreating] = useState<Tab | null>(null);
  useListShortcuts({ onNew: () => setCreating(tab) });
  const counts: Record<Tab, number | undefined> = {
    users: useUsers().data?.length,
    "service-principals": useServicePrincipals().data?.length,
    groups: useGroups().data?.length,
  };

  return (
    <PageBody>
      <PageHeader
        title="Identity"
        icon={Users}
        description="Users, service principals and groups of the account. Grants, workspace assignments and permissions given to a group apply to its members; membership is read from here, never from token claims."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(tab)} aria-keyshortcuts="n">
            {CREATE[tab]}
          </Button>
        }
      />
      <Tabs
        aria-label="Identity sections"
        value={tab}
        onValueChange={(next) => patch({ tab: next === "users" ? null : next, drawer: null, q: null, page: null }, "push")}
        items={TABS.map((t) => ({ ...t, count: counts[t.value] }))}
      >
        <TabPanel value="users">
          <UsersTab />
        </TabPanel>
        <TabPanel value="service-principals">
          <ServicePrincipalsTab />
        </TabPanel>
        <TabPanel value="groups">
          <GroupsTab />
        </TabPanel>
      </Tabs>
      <CreateUserDialog open={creating === "users"} onOpenChange={(open) => setCreating(open ? "users" : null)} />
      <CreateServicePrincipalDialog
        open={creating === "service-principals"}
        onOpenChange={(open) => setCreating(open ? "service-principals" : null)}
        onCreated={(sp) => patch({ drawer: sp.id ?? null }, "push")}
      />
      <CreateGroupDialog open={creating === "groups"} onOpenChange={(open) => setCreating(open ? "groups" : null)} onCreated={(group) => patch({ drawer: group.id }, "push")} />
    </PageBody>
  );
}
