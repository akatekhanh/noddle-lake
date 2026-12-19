import { screen } from "@testing-library/react";
import { renderWithProviders } from "@/test/render";
import { AccessChips, BrowseOnlyName, LockedState } from "./access-cues";

describe("access cues", () => {
  it("lists held privileges, or says browse only / no data access", () => {
    const { rerender } = renderWithProviders(<AccessChips standing="full" privileges={["SELECT", "MODIFY"]} />);
    expect(screen.getByText("SELECT")).toBeInTheDocument();
    expect(screen.getByText("MODIFY")).toBeInTheDocument();
    rerender(<AccessChips standing="browse" privileges={[]} />);
    expect(screen.getByText("Browse only")).toBeInTheDocument();
    rerender(<AccessChips standing="no-data" privileges={["MANAGE"]} />);
    expect(screen.getByText("No data access")).toBeInTheDocument();
    rerender(<AccessChips standing="unknown" privileges={[]} loading />);
    expect(screen.getByText("Checking...")).toBeInTheDocument();
  });

  it("mutes a browse-only name with a labelled lock", () => {
    renderWithProviders(<BrowseOnlyName name="orders" browseOnly />);
    expect(screen.getByRole("img", { name: /Browse only - you can see metadata, not data/ })).toBeInTheDocument();
  });

  it("names the privilege, the securable and who to ask", () => {
    renderWithProviders(<LockedState privilege="SELECT" securable="demo.sales.orders" ask="Ask its owner admin or a catalog admin." />);
    expect(screen.getByText("You don't have SELECT on demo.sales.orders")).toBeInTheDocument();
    expect(screen.getByText("Ask its owner admin or a catalog admin.")).toBeInTheDocument();
  });
});
