"use client";

import { Settings2 } from "lucide-react";
import { Chip, PageBody, PageHeader, TabPanel, Tabs } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { AuditLog } from "@/features/audit/audit-log";
import { MembersPanel } from "@/features/members/members-panel";
import { useIsAccountAdmin } from "@/lib/api/queries";
import { useUrlState } from "@/lib/url-state";
import { AiFunctionsPanel } from "./ai-functions/ai-functions-panel";
import { AssignmentsPanel } from "./assignments/assignments-panel";
import { ComputePoliciesPanel } from "./compute-policies/compute-policies-panel";
import { SecretScopesPanel } from "./secret-scopes/secret-scopes-panel";
import { TokensPanel } from "./tokens/tokens-panel";

const AUDIT_TAB = "audit";

type Tab = { value: string; label: string; adminOnly: boolean };

const TABS: Tab[] = [
  { value: "members", label: "Members", adminOnly: false },
  { value: "assignments", label: "Assignments", adminOnly: true },
  { value: "compute-policies", label: "Compute policies", adminOnly: false },
  { value: "secret-scopes", label: "Secret scopes", adminOnly: false },
  { value: "tokens", label: "Tokens", adminOnly: false },
  { value: "ai-functions", label: "AI functions", adminOnly: false },
  { value: AUDIT_TAB, label: "Audit log", adminOnly: true },
];

/**
 * /w/<workspace>/settings (?tab=): members; for WORKSPACE_ADMINs (and account
 * admins, who hold it everywhere) also assignments with entitlements and the
 * audit log; for everyone compute policies (admins edit), secret scopes and
 * personal access tokens. Members see the member list read-only.
 */
export function SettingsPage() {
  const { workspace } = useWorkspaceRoute();
  const accountAdmin = useIsAccountAdmin();
  const { get, patch } = useUrlState();
  const editable = workspace.level === "WORKSPACE_ADMIN" || accountAdmin.data === true;
  const tabs = TABS.filter((t) => editable || !t.adminOnly);
  const raw = get("tab");
  const tab = tabs.find((t) => t.value === raw)?.value ?? "members";

  return (
    <PageBody>
      <PageHeader
        title="Settings"
        icon={Settings2}
        eyebrow={workspace.name}
        description={
          editable
            ? "Members, assignments and entitlements, compute policies, secret scopes, tokens, AI function defaults and the audit log of this workspace. Workspace admins manage members and every job here, with no data access."
            : "Members of this workspace. Only workspace admins can change them. Compute policies you may use, secret scopes and your own tokens are in the other tabs."
        }
        facts={
          <span className="flex items-center gap-1.5">
            Your level <Chip tone={workspace.level === "WORKSPACE_ADMIN" ? "accent" : "neutral"}>{workspace.level === "WORKSPACE_ADMIN" ? "Workspace admin" : "Member"}</Chip>
          </span>
        }
      />
      <Tabs
        aria-label="Settings sections"
        value={tab}
        onValueChange={(next) => patch({ tab: next === "members" ? null : next, event: null, cursor: null, drawer: null, policy: null, scope: null }, "push")}
        items={tabs.map(({ value, label }) => ({ value, label }))}
      >
        <TabPanel value="members">
          <MembersPanel workspace={workspace} editable={editable} />
        </TabPanel>
        {editable ? (
          <TabPanel value="assignments">
            <AssignmentsPanel workspaceId={workspace.id} workspaceName={workspace.name} />
          </TabPanel>
        ) : null}
        <TabPanel value="compute-policies">
          <ComputePoliciesPanel workspaceId={workspace.id} admin={editable} />
        </TabPanel>
        <TabPanel value="secret-scopes">
          <SecretScopesPanel workspaceId={workspace.id} />
        </TabPanel>
        <TabPanel value="tokens">
          <TokensPanel workspaceId={workspace.id} workspaceName={workspace.name} admin={editable} />
        </TabPanel>
        <TabPanel value="ai-functions">
          {tab === "ai-functions" ? <AiFunctionsPanel workspaceId={workspace.id} workspaceName={workspace.name} admin={editable} /> : null}
        </TabPanel>
        {editable ? (
          <TabPanel value={AUDIT_TAB}>
            {tab === AUDIT_TAB ? (
              <>
                <p className="pb-3 text-xs text-muted">Calls made from this workspace, by anyone. Open an event for its details.</p>
                <AuditLog scope={{ kind: "workspace", workspaceId: workspace.id }} />
              </>
            ) : null}
          </TabPanel>
        ) : null}
      </Tabs>
    </PageBody>
  );
}
