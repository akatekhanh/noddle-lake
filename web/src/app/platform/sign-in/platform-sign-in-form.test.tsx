import { screen } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { PlatformSignInForm } from "./platform-sign-in-form";

// The platform console's static dev-token form (LAKE_WEB_DEV_SIGN_IN=1 only; the page decides).
describe("PlatformSignInForm (development sign-in)", () => {
  it("has no dev-user list and signs in with the name typed", async () => {
    const bodies: unknown[] = [];
    server.use(
      http.post("*/auth/platform-session", async ({ request }) => {
        bodies.push(await request.json());
        return HttpResponse.json({}, { status: 400 });
      }),
    );
    const { user } = renderWithProviders(<PlatformSignInForm next="/platform" />, { workspace: null });
    expect(screen.queryByRole("region", { name: "Dev users" })).not.toBeInTheDocument();
    await user.type(screen.getByLabelText("Platform admin"), "platform");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "platform" }]);
  });

  it("refuses a name the dev token cannot carry", async () => {
    const { user } = renderWithProviders(<PlatformSignInForm next="/platform" />, { workspace: null });
    await user.type(screen.getByLabelText("Platform admin"), "a b");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(screen.getByRole("alert")).toHaveTextContent("letters, digits");
  });
});
