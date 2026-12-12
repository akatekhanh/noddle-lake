import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { PlatformSignInForm } from "./platform-sign-in-form";

describe("PlatformSignInForm dev users", () => {
  it("lists only platform admins, with the setting they come from", () => {
    renderWithProviders(<PlatformSignInForm next="/platform" expired={false} />, { workspace: null });
    const list = screen.getByRole("region", { name: "Dev users" });
    const buttons = within(list).getAllByRole("button");
    expect(buttons).toHaveLength(1);
    expect(buttons[0]).toHaveTextContent("platform");
    expect(buttons[0]).toHaveTextContent("First name in LAKE_PLATFORM_ADMINS.");
  });

  it("fills the platform admin from a dev user and signs in as it", async () => {
    const bodies: unknown[] = [];
    server.use(
      http.post("*/auth/platform-session", async ({ request }) => {
        bodies.push(await request.json());
        return HttpResponse.json({}, { status: 400 });
      }),
    );
    const { user } = renderWithProviders(<PlatformSignInForm next="/platform" expired={false} />, { workspace: null });
    await user.click(within(screen.getByRole("region", { name: "Dev users" })).getByRole("button"));
    expect(screen.getByLabelText("Platform admin")).toHaveValue("platform");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not sign in.");
    expect(bodies).toEqual([{ principal: "platform" }]);
  });
});
