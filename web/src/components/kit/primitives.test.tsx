import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { initials, PrincipalChip } from "./avatar";
import { Breadcrumbs } from "./breadcrumbs";
import { CopyButton } from "./copy-button";
import { EmptyState } from "./empty-state";
import { FilterChips } from "./filter-chips";
import { Identifier } from "./identifier";
import { Kbd } from "./kbd";
import { FactsStrip, KeyValueList } from "./key-value";
import { UsageMeter } from "./progress";
import { SegmentedControl } from "./segmented-control";
import { Sparkline } from "./sparkline";
import { MiniStatusStrip } from "./status-strip";

describe("kit primitives", () => {
  it("copies a value and confirms it", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    render(<CopyButton value="main.sales.orders" label="Copy table name" />);
    await user.click(screen.getByRole("button", { name: "Copy table name" }));
    expect(writeText).toHaveBeenCalledWith("main.sales.orders");
    expect(await screen.findByRole("status")).toHaveTextContent("Copied");
  });

  it("renders an identifier in monospace with a copy button", () => {
    render(<Identifier value="ws_01H" copy copyLabel="Copy id" />);
    expect(screen.getByText("ws_01H").className).toContain("ident");
    expect(screen.getByRole("button", { name: "Copy id" })).toBeInTheDocument();
  });

  it("toggles filter chips in single and multi mode, and clears", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const options = [
      { value: "failed", label: "Failed", count: 3 },
      { value: "running", label: "Running" },
    ];
    const { rerender } = render(<FilterChips aria-label="Status" options={options} value={["failed"]} onChange={onChange} />);
    expect(screen.getByRole("button", { name: /Failed/ })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Running" }));
    expect(onChange).toHaveBeenLastCalledWith(["failed", "running"]);
    await user.click(screen.getByRole("button", { name: "Clear" }));
    expect(onChange).toHaveBeenLastCalledWith([]);
    rerender(<FilterChips aria-label="Status" mode="single" options={options} value={["failed"]} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "Running" }));
    expect(onChange).toHaveBeenLastCalledWith(["running"]);
  });

  it("moves a segmented control with arrow keys", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <SegmentedControl
        aria-label="View"
        value="list"
        onChange={onChange}
        options={[
          { value: "list", label: "List" },
          { value: "matrix", label: "Matrix" },
        ]}
      />,
    );
    expect(screen.getByRole("radio", { name: "List" })).toHaveAttribute("aria-checked", "true");
    screen.getByRole("radio", { name: "List" }).focus();
    await user.keyboard("{ArrowRight}");
    expect(onChange).toHaveBeenCalledWith("matrix");
  });

  it("lists details as a definition list and as a facts strip", () => {
    render(
      <>
        <KeyValueList items={[{ label: "Owner", value: "ann" }, { label: "Comment", value: null }, { label: "Hidden", value: "x", hidden: true }]} />
        <FactsStrip items={[{ label: "Mode", value: "saas" }, { label: "Id", value: "a1", mono: true, copy: "a1" }]} />
      </>,
    );
    expect(screen.getByText("Owner").tagName).toBe("DT");
    expect(screen.queryByText("Hidden")).not.toBeInTheDocument();
    expect(screen.getByText("saas")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy id" })).toBeInTheDocument();
  });

  it("links parent crumbs and marks the current page", () => {
    render(<Breadcrumbs items={[{ label: "Catalog", href: "/w/default/catalog" }, { label: "sales" }]} />);
    expect(screen.getByRole("link", { name: "Catalog" })).toHaveAttribute("href", "/w/default/catalog");
    expect(screen.getByText("sales")).toHaveAttribute("aria-current", "page");
  });

  it("summarises a run strip for screen readers and pads missing history", () => {
    const { container } = render(<MiniStatusStrip slots={5} items={[{ status: "SUCCEEDED" }, { status: "failed" }, { status: "running" }]} />);
    expect(screen.getByRole("img")).toHaveAccessibleName("Last 3 runs: 1 succeeded, 1 failed, 1 running");
    expect(container.querySelectorAll("[aria-hidden]")).toHaveLength(5);
  });

  it("draws a sparkline with a label and shows usage against a limit", () => {
    render(
      <>
        <Sparkline aria-label="Durations" values={[1, 3, null, 2]} />
        <UsageMeter label="Workspaces" used={12} limit={10} />
      </>,
    );
    expect(screen.getByRole("img", { name: "Durations" }).querySelectorAll("polyline")).toHaveLength(2);
    const bar = screen.getByRole("progressbar", { name: "Workspaces: 12 of 10" });
    expect(bar.firstElementChild!.className).toContain("bg-destructive");
  });

  it("derives initials and names a principal's kind", () => {
    expect(initials("ann@acme.example")).toBe("AN");
    expect(initials("data-eng")).toBe("DE");
    render(<PrincipalChip name="data-eng" kind="group" />);
    expect(screen.getByText("(Group)")).toBeInTheDocument();
  });

  it("spells Mod for assistive tech", () => {
    render(<Kbd keys={["Mod", "K"]} />);
    expect(screen.getByLabelText(/^(Control|Command) K$/)).toBeInTheDocument();
  });

  it("offers to clear filters when nothing matches", async () => {
    const user = userEvent.setup();
    const onClear = vi.fn();
    render(<EmptyState kind="no-matches" onClearFilters={onClear} />);
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(onClear).toHaveBeenCalledOnce();
  });
});
