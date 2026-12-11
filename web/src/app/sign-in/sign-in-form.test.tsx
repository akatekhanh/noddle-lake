import { screen } from "@testing-library/react";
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

  it("refuses a name the dev token cannot carry", async () => {
    const { user } = renderWithProviders(<SignInForm next="/" expired />);
    expect(screen.getByText(/session ended/)).toBeInTheDocument();
    await user.type(screen.getByLabelText("Principal name"), "a b");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(screen.getByRole("alert")).toHaveTextContent("letters, digits");
  });
});
