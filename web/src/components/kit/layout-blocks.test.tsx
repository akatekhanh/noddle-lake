import { render, screen } from "@testing-library/react";
import { Library } from "lucide-react";
import { Card } from "./card";
import { Chip } from "./chip";
import { PageHeader } from "./page-header";
import { StatTile } from "./stat-tile";

describe("PageHeader", () => {
  it("renders title, eyebrow, facts and actions", () => {
    render(<PageHeader title="sales" icon={Library} eyebrow="Catalog" facts={<span>Owner ann</span>} actions={<button>Create schema</button>} />);
    expect(screen.getByRole("heading", { level: 1, name: "sales" })).toBeInTheDocument();
    expect(screen.getByText("Catalog")).toBeInTheDocument();
    expect(screen.getByText("Owner ann")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create schema" })).toBeInTheDocument();
  });

  it("takes an element icon and keeps a minimum title width so actions wrap under it on phones", () => {
    const { container } = render(
      <PageHeader
        title="orders"
        icon={<span data-testid="object-icon" />}
        breadcrumbs={[{ label: "Catalog", href: "/c" }, { label: "orders" }]}
        facts={[{ label: "Owner", value: "ann" }]}
        actions={<button>Query</button>}
      />,
    );
    expect(screen.getByTestId("object-icon")).toBeInTheDocument();
    const title = container.querySelector('[data-slot="page-title"]')!;
    const actions = container.querySelector('[data-slot="page-actions"]')!;
    expect(title.className).toContain("min-w-[min(100%,12rem)]");
    expect(title.parentElement).toBe(actions.parentElement);
    expect(title.parentElement!.className).toContain("flex-wrap");
    expect(screen.getByText("ann")).toBeInTheDocument();
  });
});

describe("Card", () => {
  it("renders a titled section with a footer", () => {
    render(<Card title="Grants" footer="1 of 1">rows</Card>);
    expect(screen.getByRole("heading", { name: "Grants" })).toBeInTheDocument();
    expect(screen.getByText("1 of 1")).toBeInTheDocument();
  });
});

describe("StatTile", () => {
  it("shows the value, or a skeleton while loading", () => {
    const { rerender } = render(<StatTile label="Catalogs" value="12" />);
    expect(screen.getByText("12")).toBeInTheDocument();
    rerender(<StatTile label="Catalogs" value="12" loading />);
    expect(screen.queryByText("12")).not.toBeInTheDocument();
  });
});

describe("Chip", () => {
  it("offers a labelled remove button when removable", () => {
    const onRemove = vi.fn();
    render(<Chip onRemove={onRemove} removeLabel="Revoke SELECT">SELECT</Chip>);
    screen.getByRole("button", { name: "Revoke SELECT" }).click();
    expect(onRemove).toHaveBeenCalledOnce();
  });
});
