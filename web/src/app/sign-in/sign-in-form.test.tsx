import { screen } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { SignInForm } from "./sign-in-form";

// The static dev-token form (LAKE_WEB_DEV_SIGN_IN=1 only; the page decides).
function captureBodies(answer: Record<string, unknown> = {}): unknown[] {
  const bodies: unknown[] = [];
  server.use(
    http.post("*/auth/session", async ({ request }) => {
      bodies.push(await request.json());
      return HttpResponse.json(answer, { status: 400 });
    }),
  );
  return bodies;
}

describe("SignInForm (development sign-in)", () => {
  it("stores only the principal", async () => {
    const bodies = captureBodies();
    const { user } = renderWithProviders(<SignInForm next="/" />);
    expect(screen.getByRole("heading", { name: "Development sign-in" })).toBeInTheDocument();
    await user.type(screen.getByLabelText("Principal name"), "alice");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "alice" }]);
  });

  it("names the account when one is given", async () => {
    const bodies = captureBodies();
    const { user } = renderWithProviders(<SignInForm next="/" />);
    await user.type(screen.getByLabelText("Account"), "acme");
    await user.type(screen.getByLabelText("Principal name"), "alice");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "alice", account: "acme" }]);
  });

  it("refuses an account name createAccount would refuse", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" />);
    await user.type(screen.getByLabelText("Account"), "Acme_EU");
    await user.type(screen.getByLabelText("Principal name"), "alice");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(screen.getByRole("alert")).toHaveTextContent("lowercase letters");
  });

  it("refuses a name the dev token cannot carry", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" />);
    await user.type(screen.getByLabelText("Principal name"), "a b");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(screen.getByRole("alert")).toHaveTextContent("letters, digits");
  });

  it("locks the account of an account host and sends the page asked for", async () => {
    const bodies = captureBodies({ message: "nope" });
    const host = { kind: "account" as const, account: "acme", bootstrapAccount: "dev", platformUrl: "http://platform.localhost:3470/platform/sign-in" };
    const { user } = renderWithProviders(<SignInForm next="/account" host={host} />);
    const account = screen.getByLabelText("Account");
    expect(account).toHaveValue("acme");
    expect(account).toHaveAttribute("readonly");
    await user.type(screen.getByLabelText("Principal name"), "acme-admin");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("nope");
    expect(bodies).toEqual([{ principal: "acme-admin", account: "acme", next: "/account" }]);
  });
});
