import { screen, within } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { IdentityPage } from "./identity-page";

describe("IdentityPage", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("creates a group, adds and removes a member", async () => {
    const { user } = renderWithProviders(<IdentityPage />, { url: "/account/identity?tab=groups", workspace: null, principal: "root" });
    expect(await screen.findByRole("row", { name: /analysts/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Create group" }));
    await user.type(screen.getByLabelText("Name"), "finance");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Group finance created.")).toBeInTheDocument();
    expect(currentUrl().searchParams.get("drawer")).toBe(db.current.groupIds.finance);

    const panel = await screen.findByRole("dialog", { name: "finance" });
    await user.type(within(panel).getByLabelText("User"), "bob");
    await user.click(within(panel).getByRole("button", { name: "Add" }));
    expect(await within(panel).findByRole("row", { name: /bob/ })).toBeInTheDocument();
    expect(db.current.groupMembers.finance).toEqual(["bob"]);

    await user.click(within(panel).getByRole("button", { name: "Remove bob" }));
    await user.click(within(screen.getByRole("dialog", { name: "Remove from group" })).getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("bob removed from finance.")).toBeInTheDocument();
    expect(db.current.groupMembers.finance).toEqual([]);
  });

  it("deletes a group after a confirmation naming the effect", async () => {
    db.current.groupMembers.analysts = ["ann", "bob"];
    const { user } = renderWithProviders(<IdentityPage />, { url: "/account/identity?tab=groups", workspace: null, principal: "root" });
    await user.click(await screen.findByText("analysts"));
    const panel = await screen.findByRole("dialog", { name: "analysts" });
    await user.click(await within(panel).findByRole("button", { name: "Delete" }));
    const confirm = screen.getByRole("dialog", { name: "Delete group" });
    expect(confirm).toHaveTextContent("2 memberships");
    expect(confirm).toHaveTextContent("stops applying");
    expect(db.current.groups).toContain("analysts");
    await user.click(within(confirm).getByRole("button", { name: "Delete group" }));
    expect(await screen.findByText("Group analysts deleted.")).toBeInTheDocument();
    expect(db.current.groups).not.toContain("analysts");
    expect(await screen.findByText("No groups")).toBeInTheDocument();
  });
});
