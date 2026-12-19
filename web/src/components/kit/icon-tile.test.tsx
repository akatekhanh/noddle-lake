import { render, screen } from "@testing-library/react";
import { Library } from "lucide-react";
import { IconTile, InitialsTile, isIconComponent, tileInitials } from "./icon-tile";
import { PageHeader } from "./page-header";

describe("IconTile", () => {
  it("tells icon components from elements", () => {
    expect(isIconComponent(Library)).toBe(true);
    expect(isIconComponent(<span />)).toBe(false);
    expect(isIconComponent("x")).toBe(false);
  });

  it("draws a component in a tile and an element as is", () => {
    const { container } = render(<IconTile icon={Library} tone="accent" />);
    expect(container.querySelector("svg")).not.toBeNull();
    render(<IconTile icon={<b>own tile</b>} />);
    expect(screen.getByText("own tile")).toBeInTheDocument();
  });

  it("takes initials of names", () => {
    expect(tileInitials("analytics")).toBe("AN");
    expect(tileInitials("data-eng")).toBe("DE");
    render(<InitialsTile label="acme corp" />);
    expect(screen.getByText("AC")).toBeInTheDocument();
  });

  it("lets a page header take an element as its icon", () => {
    render(<PageHeader title="orders" icon={<i data-testid="object-icon" />} description="A table" />);
    expect(screen.getByTestId("object-icon")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "orders", level: 1 })).toBeInTheDocument();
  });
});
