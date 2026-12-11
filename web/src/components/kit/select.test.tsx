import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { Select } from "./select";

function Harness() {
  const [value, setValue] = useState("a");
  return (
    <>
      <Select aria-label="Mode" value={value} onValueChange={setValue} options={[{ value: "a", label: "Alpha" }, { value: "b", label: "Beta" }]} />
      <output>{value}</output>
    </>
  );
}

describe("Select", () => {
  it("shows the current option and changes it", async () => {
    render(<Harness />);
    const trigger = screen.getByRole("combobox", { name: "Mode" });
    expect(trigger).toHaveTextContent("Alpha");
    await userEvent.click(trigger);
    await userEvent.click(await screen.findByRole("option", { name: "Beta" }));
    expect(screen.getByRole("status")).toHaveTextContent("b");
  });
});
