import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { TabPanel, Tabs } from "./tabs";

describe("Tabs", () => {
  it("shows the active panel and reports a switch", async () => {
    const onValueChange = vi.fn();
    render(
      <Tabs aria-label="Sections" value="one" onValueChange={onValueChange} items={[{ value: "one", label: "One" }, { value: "two", label: "Two", count: 3 }]}>
        <TabPanel value="one">first</TabPanel>
        <TabPanel value="two">second</TabPanel>
      </Tabs>,
    );
    expect(screen.getByRole("tabpanel")).toHaveTextContent("first");
    expect(screen.getByRole("tab", { name: /Two\s*3/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("tab", { name: /Two/ }));
    expect(onValueChange).toHaveBeenCalledWith("two");
  });
});
