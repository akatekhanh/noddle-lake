import { screen, within } from "@testing-library/react";
import { db, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { permissions } from "@/test/msw/fake-permissions";
import { seedAssignment, seedToken, settings } from "@/test/msw/fake-settings";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { SettingsPage } from "./settings-page";

const ADMIN_WS = { ...TEST_WORKSPACE, level: "WORKSPACE_ADMIN" as const };
const MEMBER_WS = { ...TEST_WORKSPACE, level: "MEMBER" as const };

function asAdmin(url: string) {
  db.current.members[TEST_WORKSPACE.id] = [{ principal: "ann", roles: ["WORKSPACE_ADMIN"] }];
  return renderWithProviders(<SettingsPage />, { url, workspace: ADMIN_WS });
}

function asMember(url: string) {
  caller.principal = "bob";
  db.current.members[TEST_WORKSPACE.id] = [
    { principal: "ann", roles: ["WORKSPACE_ADMIN"] },
    { principal: "bob", roles: ["MEMBER"] },
  ];
  return renderWithProviders(<SettingsPage />, { url, principal: "bob", workspace: MEMBER_WS });
}

describe("Settings > Assignments", () => {
  it("edits entitlements per principal and shows group-inherited ones", async () => {
    db.current.groupMembers.analysts = ["carol"];
    seedAssignment(TEST_WORKSPACE.id, "analysts", ["SQL_ACCESS", "CONSUMER_ACCESS"]);
    seedAssignment(TEST_WORKSPACE.id, "carol", ["WORKSPACE_ACCESS"]);
    const { user } = asAdmin("/w/default/settings?tab=assignments");
    const carol = await screen.findByRole("row", { name: /carol/ });
    expect(within(carol).getByRole("checkbox", { name: "WORKSPACE_ACCESS for carol" })).toBeChecked();
    expect(within(carol).getByRole("checkbox", { name: "SQL_ACCESS for carol" })).not.toBeChecked();
    // SQL and Consumer; jsdom ignores CSS, so the phone-only copy of Consumer under the name counts too.
    expect(within(carol).getAllByText("inherited")).toHaveLength(3);
    const group = screen.getByRole("row", { name: /analysts/ });
    expect(within(group).getByText("group")).toBeInTheDocument();

    // [0] is the phone-only copy under the name (hidden from sm up); [1] is the column.
    await user.click(within(carol).getAllByRole("checkbox", { name: "ALLOW_COMPUTE_CREATE for carol" })[1]!);
    expect(await screen.findByText("carol: ALLOW_COMPUTE_CREATE added.")).toBeInTheDocument();
    expect(settings.current.assignmentWrites.at(-1)).toEqual({ principal: "carol", entitlements: ["WORKSPACE_ACCESS", "ALLOW_COMPUTE_CREATE"] });

    await user.click(within(screen.getByRole("row", { name: /carol/ })).getByRole("checkbox", { name: "WORKSPACE_ADMIN for carol" }));
    const row = await screen.findByRole("row", { name: /carol/ });
    expect(await within(row).findAllByText("as admin")).not.toHaveLength(0);
    expect(within(row).getByRole("checkbox", { name: "SQL_ACCESS for carol" })).toBeDisabled();
  });

  it("refuses to clear the last entitlement and assigns a new principal with the defaults", async () => {
    seedAssignment(TEST_WORKSPACE.id, "dave", ["SQL_ACCESS"]);
    const { user } = asAdmin("/w/default/settings?tab=assignments");
    const dave = await screen.findByRole("row", { name: /dave/ });
    await user.click(within(dave).getByRole("checkbox", { name: "SQL_ACCESS for dave" }));
    expect(await screen.findByText("dave needs at least one entitlement; remove the assignment instead.")).toBeInTheDocument();
    expect(settings.current.assignmentWrites).toEqual([]);

    await user.type(screen.getByLabelText("User, service principal or group"), "erin");
    await user.click(screen.getByRole("button", { name: "Assign" }));
    expect(await screen.findByText("erin assigned to default.")).toBeInTheDocument();
    expect(settings.current.assignmentWrites).toEqual([{ principal: "erin", entitlements: ["WORKSPACE_ACCESS", "SQL_ACCESS"] }]);
  });

  it("is not offered to members", async () => {
    asMember("/w/default/settings?tab=assignments");
    expect(await screen.findByRole("row", { name: /bob/ })).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "Assignments" })).not.toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Tokens" })).toBeInTheDocument();
  });
});

describe("Settings > Secret scopes", () => {
  it("creates a scope, puts a write-only secret and edits the scope's ACL", async () => {
    const { user } = asAdmin("/w/default/settings?tab=secret-scopes");
    await user.click(await screen.findByRole("button", { name: "Create scope" }));
    const dialog = screen.getByRole("dialog", { name: "Create secret scope" });
    await user.type(within(dialog).getByLabelText("Name"), "deploy");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Secret scope deploy created. You hold MANAGE on it.")).toBeInTheDocument();
    const scope = settings.current.secretScopes[0]!;
    expect(currentUrl().searchParams.get("scope")).toBe(scope.id);

    const panel = await screen.findByRole("dialog", { name: "deploy" });
    await user.type(within(panel).getByLabelText("Key"), "db_password");
    await user.type(within(panel).getByLabelText("Value"), "hunter2");
    await user.click(within(panel).getByRole("button", { name: "Store secret" }));
    expect(await screen.findByText("Secret db_password stored in deploy.")).toBeInTheDocument();
    expect(settings.current.secretValuesSent[`${scope.id}/db_password`]).toBe("hunter2");
    expect(await within(panel).findByText("db_password")).toBeInTheDocument();
    expect(within(panel).getByLabelText("Value")).toHaveValue("");
    expect(panel).not.toHaveTextContent("hunter2");
    // The value went to the data plane's query gateway with a data token.
    expect(db.current.dataTokens.length).toBeGreaterThan(0);

    await user.click(within(panel).getByRole("button", { name: "Delete secret db_password" }));
    const confirm = screen.getByRole("dialog", { name: "Delete secret" });
    await user.click(within(confirm).getByRole("button", { name: "Delete secret" }));
    expect(await screen.findByText("Secret db_password deleted from deploy.")).toBeInTheDocument();
    expect(settings.current.secrets[scope.id!]).toEqual([]);
    expect(await within(panel).findByText("No secrets")).toBeInTheDocument();

    await user.click(within(panel).getByRole("tab", { name: "Permissions" }));
    await user.click(await within(panel).findByRole("button", { name: "Grant" }));
    const grant = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(grant).getByLabelText("Principal"), "analysts");
    await user.click(within(grant).getByRole("combobox", { name: "Level" }));
    expect(await screen.findByRole("option", { name: "WRITE" })).toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "READ" }));
    await user.click(within(grant).getByRole("button", { name: "Grant" }));
    expect(await within(panel).findByRole("row", { name: /analysts/ })).toBeInTheDocument();
    expect(permissions.current.writes.at(-1)).toEqual({ method: "PATCH", key: `secret-scopes/${scope.id}`, body: { access_control_list: [{ principal: "analysts", level: "READ" }] } });
  });
});

describe("Settings > Tokens", () => {
  it("shows a new token once and revokes one", async () => {
    caller.principal = "ann";
    const { user } = asAdmin("/w/default/settings?tab=tokens");
    expect(await screen.findByText("No tokens")).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Generate token" })[0]!);
    const dialog = screen.getByRole("dialog", { name: "Generate token" });
    await user.type(within(dialog).getByLabelText("Comment"), "ci");
    await user.clear(within(dialog).getByLabelText("Lifetime (days)"));
    await user.type(within(dialog).getByLabelText("Lifetime (days)"), "120");
    await user.click(within(dialog).getByRole("button", { name: "Generate" }));
    expect(within(dialog).getByText("Enter 1 to 90 days.")).toBeInTheDocument();
    await user.clear(within(dialog).getByLabelText("Lifetime (days)"));
    await user.type(within(dialog).getByLabelText("Lifetime (days)"), "7");
    await user.click(within(dialog).getByRole("button", { name: "Generate" }));
    const shown = await screen.findByRole("dialog", { name: "New token" });
    const value = settings.current.tokens[0]!.value;
    expect(shown).toHaveTextContent(value);
    await user.click(within(shown).getByRole("button", { name: "Done" }));
    const row = await screen.findByRole("row", { name: /tok-1/ });
    expect(document.body).not.toHaveTextContent(value);

    await user.click(within(row).getByRole("button", { name: "Revoke token ci" }));
    await user.click(within(screen.getByRole("dialog", { name: "Revoke token" })).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByText("Token revoked.")).toBeInTheDocument();
    expect(settings.current.tokens).toEqual([]);
  });

  it("lists only the member's own tokens and hides token permissions", async () => {
    seedToken("ann", "ann's script");
    seedToken("bob", "bob's laptop");
    asMember("/w/default/settings?tab=tokens");
    expect(await screen.findByRole("row", { name: /bob's laptop/ })).toBeInTheDocument();
    expect(screen.queryByRole("row", { name: /ann's script/ })).not.toBeInTheDocument();
    expect(screen.queryByText("Who may use tokens")).not.toBeInTheDocument();
  });
});

describe("Settings > Compute policies", () => {
  it("lets an admin create a policy and grant CAN_USE through the permissions API", async () => {
    const { user } = asAdmin("/w/default/settings?tab=compute-policies");
    await user.click(await screen.findByRole("button", { name: "Create policy" }));
    const dialog = screen.getByRole("dialog", { name: "Create compute policy" });
    await user.type(within(dialog).getByLabelText("Name"), "small-only");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText(/Compute policy small-only created/)).toBeInTheDocument();
    expect(settings.current.computePolicies[0]).toMatchObject({ name: "small-only", engines: ["duckdb"], max_workers: 4, allow_serverless: true });

    await user.click(await screen.findByRole("button", { name: "Permissions of small-only" }));
    const panel = await screen.findByRole("dialog", { name: "small-only" });
    await user.click(await within(panel).findByRole("button", { name: "Grant" }));
    const grant = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(grant).getByLabelText("Principal"), "analysts");
    await user.click(within(grant).getByRole("button", { name: "Grant" }));
    expect(await within(panel).findByRole("row", { name: /analysts/ })).toHaveTextContent("CAN_USE");
  });

  it("lets an admin edit a policy's limits", async () => {
    const id = crypto.randomUUID();
    settings.current.computePolicies.push({ id, name: "shared", engines: ["duckdb"], sizes: ["Small"], max_workers: 2, allow_serverless: false, max_auto_stop_minutes: 30 });
    const { user } = asAdmin("/w/default/settings?tab=compute-policies");
    await user.click(await screen.findByRole("button", { name: "Edit shared" }));
    const dialog = screen.getByRole("dialog", { name: "Edit compute policy" });
    expect(within(dialog).getByLabelText("Max workers")).toHaveValue("2");
    await user.clear(within(dialog).getByLabelText("Max workers"));
    await user.type(within(dialog).getByLabelText("Max workers"), "8");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await screen.findByText(/Compute policy shared updated/)).toBeInTheDocument();
    expect(settings.current.computePolicies).toEqual([
      { id, name: "shared", engines: ["duckdb"], sizes: ["Small"], max_workers: 8, allow_serverless: false, max_auto_stop_minutes: 30 },
    ]);
    expect(await screen.findByRole("row", { name: /up to 8 workers/ })).toBeInTheDocument();
  });

  it("shows members the policies read-only", async () => {
    settings.current.computePolicies.push({ id: crypto.randomUUID(), name: "shared", engines: ["duckdb"] });
    asMember("/w/default/settings?tab=compute-policies");
    expect(await screen.findByRole("row", { name: /shared/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Create policy" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Delete shared" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Edit shared" })).not.toBeInTheDocument();
  });
});
