import { screen } from "@testing-library/react";
import { renderWithProviders } from "@/test/render";
import { hostLine } from "./sign-in-host";
import { SsoSignIn } from "./sso-sign-in";

describe("the SSO sign-in card", () => {
  it("offers one SSO action and no persona or role picker", () => {
    renderWithProviders(<SsoSignIn console="account" next="/w/sales" line={hostLine(undefined)} ready />, { workspace: null });
    const action = screen.getByRole("button", { name: "Continue with SSO" });
    expect(action).toBeEnabled();
    const form = action.closest("form")!;
    expect(form).toHaveAttribute("action", "/auth/login");
    expect(form).toHaveAttribute("method", "get");
    expect(new FormData(form).get("next")).toBe("/w/sales");
    expect(new FormData(form).get("console")).toBeNull();
    expect(screen.getAllByRole("button")).toHaveLength(1);
    expect(screen.queryByRole("region", { name: "Dev users" })).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Principal name")).not.toBeInTheDocument();
  });

  it("signs the platform console in through the staff realm", () => {
    renderWithProviders(<SsoSignIn console="platform" consoleName="Platform console" next="/platform" line="Staff only." ready />, { workspace: null });
    const form = screen.getByRole("button", { name: "Continue with SSO" }).closest("form")!;
    expect(new FormData(form).get("console")).toBe("platform");
  });

  it("says why the user is back, and when SSO is not configured", () => {
    renderWithProviders(<SsoSignIn console="account" next="/" line="x" notice="Your session ended." ready={false} />, { workspace: null });
    expect(screen.getByRole("status")).toHaveTextContent("Your session ended.");
    expect(screen.getByRole("button", { name: "Continue with SSO" })).toBeDisabled();
    expect(screen.getByText(/not configured/)).toBeInTheDocument();
  });

  it("names what each host signs in to", () => {
    const base = { bootstrapAccount: "dev", platformUrl: "http://platform.localhost:3470/platform/sign-in" };
    expect(hostLine({ ...base, kind: "account", account: "acme" })).toContain("Account console of acme");
    expect(hostLine({ ...base, kind: "workspace", deployment: "sales-x7k2qp" })).toContain("sales-x7k2qp");
    expect(hostLine({ ...base, kind: "bare" })).toContain("choose your account");
  });
});
