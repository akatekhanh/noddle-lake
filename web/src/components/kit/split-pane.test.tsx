import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SplitPane } from "./split-pane";

describe("SplitPane", () => {
  it("resizes with the keyboard within bounds and remembers the size", async () => {
    const user = userEvent.setup();
    render(<SplitPane defaultSize={200} minSize={160} maxSize={400} storageKey="test.split" handleLabel="Resize tree" first="tree" second="editor" />);
    const handle = screen.getByRole("separator", { name: "Resize tree" });
    expect(handle).toHaveAttribute("aria-valuenow", "200");
    handle.focus();
    await user.keyboard("{ArrowRight}");
    expect(handle).toHaveAttribute("aria-valuenow", "216");
    expect(window.localStorage.getItem("test.split")).toBe("216");
    await user.keyboard("{Home}");
    expect(handle).toHaveAttribute("aria-valuenow", "160");
  });
});
