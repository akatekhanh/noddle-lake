import { render, screen } from "@testing-library/react";
import { EmptyState } from "./empty-state";

describe("EmptyState", () => {
  it.each([
    ["no-data", "Nothing here yet"],
    ["no-matches", "No matches"],
    ["no-permission", "You do not have access"],
  ] as const)("has a distinct default for %s", (kind, title) => {
    const { container } = render(<EmptyState kind={kind} />);
    expect(screen.getByText(title)).toBeInTheDocument();
    expect(container.firstChild).toHaveAttribute("data-empty", kind);
  });

  it("announces errors and renders an action", () => {
    render(<EmptyState kind="error" action={<button>Retry</button>} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Could not load this");
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });
});
