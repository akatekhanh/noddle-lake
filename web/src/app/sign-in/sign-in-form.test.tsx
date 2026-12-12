import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { SignInForm } from "./sign-in-form";

describe("SignInForm", () => {
  it("stores only the principal", async () => {
    const bodies: unknown[] = [];
    server.use(
      http.post("*/auth/session", async ({ request }) => {
        bodies.push(await request.json());
        return HttpResponse.json({}, { status: 400 });
      }),
    );
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} />);
    expect(screen.getByRole("heading", { name: "Development sign-in" })).toBeInTheDocument();
    await user.type(screen.getByLabelText("Principal name"), "alice");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "alice" }]);
  });

  it("names the account when one is given", async () => {
    const bodies: unknown[] = [];
    server.use(
      http.post("*/auth/session", async ({ request }) => {
        bodies.push(await request.json());
        return HttpResponse.json({}, { status: 400 });
      }),
    );
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} />);
    await user.type(screen.getByLabelText("Account"), "acme");
    await user.type(screen.getByLabelText("Principal name"), "alice");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "alice", account: "acme" }]);
  });

  it("refuses an account name createAccount would refuse", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} />);
    await user.type(screen.getByLabelText("Account"), "Acme_EU");
    await user.type(screen.getByLabelText("Principal name"), "alice");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(screen.getByRole("alert")).toHaveTextContent("lowercase letters");
  });

  it("refuses a name the dev token cannot carry", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" expired />);
    expect(screen.getByText(/session ended/)).toBeInTheDocument();
    await user.type(screen.getByLabelText("Principal name"), "a b");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(screen.getByRole("alert")).toHaveTextContent("letters, digits");
  });
});

describe("SignInForm dev users", () => {
  it("lists the account and workspace personas, not platform admins or service principals", () => {
    renderWithProviders(<SignInForm next="/" expired={false} />);
    const list = screen.getByRole("region", { name: "Dev users" });
    expect(within(list).getByRole("group", { name: "Account console" })).toBeInTheDocument();
    const workspace = within(list).getByRole("group", { name: "Workspace analytics" });
    expect(within(workspace).getByRole("button", { name: /analyst/ })).toBeInTheDocument();
    expect(within(list).queryByRole("button", { name: /^platform/ })).not.toBeInTheDocument();
    expect(within(list).queryByRole("button", { name: /sp-etl/ })).not.toBeInTheDocument();
  });

  it("fills the principal from a dev user and signs in as it", async () => {
    const bodies: unknown[] = [];
    server.use(
      http.post("*/auth/session", async ({ request }) => {
        bodies.push(await request.json());
        return HttpResponse.json({}, { status: 400 });
      }),
    );
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} />);
    const analyst = screen.getByRole("button", { name: /analyst/ });
    await user.click(analyst);
    expect(analyst).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByLabelText("Principal name")).toHaveValue("analyst");
    expect(screen.getByLabelText("Account")).toHaveValue("");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "analyst" }]);
  });

  it("fills the account of a persona in another tenant", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} />);
    await user.click(screen.getByRole("button", { name: /acme-admin/ }));
    expect(screen.getByLabelText("Account")).toHaveValue("acme");
    expect(screen.getByLabelText("Principal name")).toHaveValue("acme-admin");
  });

  it("drops the chosen dev user once a field is edited", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} />);
    const viewer = screen.getByRole("button", { name: /viewer/ });
    await user.click(viewer);
    await user.type(screen.getByLabelText("Principal name"), "-2");
    expect(viewer).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByLabelText("Principal name")).toHaveValue("viewer-2");
  });
});
