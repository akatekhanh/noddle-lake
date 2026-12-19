import { fireEvent, render, screen, within } from "@testing-library/react";
import type { ChartData } from "../aggregate";
import { CartesianChart } from "./cartesian-chart";
import { PieChart } from "./pie-chart";

const data: ChartData = {
  xKind: "category",
  xs: ["eu", "us", "apac"],
  series: [
    { key: "2025", label: "2025", values: [4, 12, 30] },
    { key: "2026", label: "2026", values: [6, null, 20000] },
  ],
  folded: 0,
};

describe("charts", () => {
  it("draws a bar chart with gridline ticks, x labels and a legend for two series", () => {
    const { container } = render(<CartesianChart data={data} kind="bar" label="Sales by region" />);
    const svg = screen.getByRole("img", { name: /Sales by region: bar chart, 3 points, 2 series/ });
    expect(within(svg).getByText("0")).toBeInTheDocument();
    expect(within(svg).getByText("20K")).toBeInTheDocument();
    expect(within(svg).getByText("apac")).toBeInTheDocument();
    const legend = screen.getByRole("list", { name: "Legend" });
    expect(within(legend).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["2025", "2026"]);
    // Five bars: the null value draws nothing.
    expect(container.querySelectorAll("g[data-series] path")).toHaveLength(5);
  });

  it("shows every series at the hovered x and moves with the arrow keys", () => {
    render(<CartesianChart data={data} kind="line" label="Trend" />);
    const svg = screen.getByRole("img", { name: /Trend: line chart/ });
    fireEvent.keyDown(svg, { key: "ArrowRight" });
    const tip = screen.getByRole("tooltip");
    expect(tip).toHaveTextContent("eu");
    expect(tip).toHaveTextContent("4");
    expect(tip).toHaveTextContent("6");
    fireEvent.keyDown(svg, { key: "ArrowRight" });
    expect(screen.getByRole("tooltip")).toHaveTextContent("us");
    expect(screen.getByRole("tooltip")).toHaveTextContent("-");
    fireEvent.keyDown(svg, { key: "Escape" });
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
  });

  it("has no legend for a single series", () => {
    render(<CartesianChart data={{ ...data, series: [data.series[0]!] }} kind="area" label="One" />);
    expect(screen.queryByRole("list", { name: "Legend" })).not.toBeInTheDocument();
  });

  it("names every pie slice with its share", () => {
    render(
      <PieChart
        label="Mix"
        slices={[
          { label: "eu", value: 3 },
          { label: "us", value: 1 },
        ]}
      />,
    );
    expect(screen.getByRole("img", { name: "Mix: eu 75%, us 25%" })).toBeInTheDocument();
    fireEvent.focus(screen.getByLabelText("eu: 3 (75%)"));
    expect(screen.getByRole("tooltip")).toHaveTextContent("75%");
  });
});
