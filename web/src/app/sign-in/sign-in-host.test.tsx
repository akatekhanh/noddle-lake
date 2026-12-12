import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { DEV_PERSONAS } from "@/lib/session/dev-personas";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { SignInForm } from "./sign-in-form";
import { hostHints, hostPersonas, type SignInHost } from "./sign-in-host";

const base = { bootstrapAccount: "dev", platformUrl: "http://platform.localhost:3470/platform/sign-in" };
const acmeHost: SignInHost = { ...base, kind: "account", account: "acme" };
const devHost: SignInHost = { ...base, kind: "account", account: "dev" };
const bare: SignInHost = { ...base, kind: "bare" };

function captureBodies(): unknown[] {
  const bodies: unknown[] = [];
  server.use(
    http.post("*/auth/session", async ({ request }) => {
      bodies.push(await request.json());
      return HttpResponse.json({ message: "nope" }, { status: 400 });
    }),
  );
  return bodies;
}

describe("sign-in on a console host", () => {
  it("offers an account host only its own account's dev users", () => {
    expect(hostPersonas(DEV_PERSONAS, acmeHost).map((p) => p.principal)).toEqual(["acme-admin"]);
    const dev = hostPersonas(DEV_PERSONAS, devHost).map((p) => p.principal);
    expect(dev).toContain("analyst");
    expect(dev).not.toContain("acme-admin");
    expect(hostPersonas(DEV_PERSONAS, bare)).toHaveLength(DEV_PERSONAS.length);
  });

  it("sends each dev user to its own console", () => {
    const analyst = DEV_PERSONAS.find((p) => p.principal === "analyst")!;
    const admin = DEV_PERSONAS.find((p) => p.principal === "admin")!;
    expect(hostHints(analyst, "/")).toEqual({ workspace: "analytics", next: "/" });
    expect(hostHints(admin, "/account")).toEqual({ console: "account", next: "/account" });
    expect(hostHints(null, "/w/x")).toEqual({ next: "/w/x" });
  });

  it("locks the account of an account host and names the dev user's console", async () => {
    const bodies = captureBodies();
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} host={acmeHost} />);
    const account = screen.getByLabelText("Account");
    expect(account).toHaveValue("acme");
    expect(account).toHaveAttribute("readonly");
    const list = screen.getByRole("region", { name: "Dev users" });
    expect(within(list).queryByRole("button", { name: /analyst/ })).not.toBeInTheDocument();
    await user.click(within(list).getByRole("button", { name: /acme-admin/ }));
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("nope");
    expect(bodies).toEqual([{ principal: "acme-admin", account: "acme", console: "account", next: "/" }]);
  });

  it("sends a workspace dev user's workspace from the bare domain, and links the platform host", async () => {
    const bodies = captureBodies();
    const { user } = renderWithProviders(<SignInForm next="/" expired={false} host={bare} />);
    expect(screen.getByRole("link", { name: "platform console" })).toHaveAttribute("href", base.platformUrl);
    await user.click(screen.getByRole("button", { name: /analyst/ }));
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("nope");
    expect(bodies).toEqual([{ principal: "analyst", workspace: "analytics", next: "/" }]);
  });
});
