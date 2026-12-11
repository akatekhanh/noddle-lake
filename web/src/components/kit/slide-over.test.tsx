import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { Dialog } from "./dialog";
import { SlideOver } from "./slide-over";

function Nested() {
  const [panel, setPanel] = useState(true);
  const [dialog, setDialog] = useState(true);
  return (
    <SlideOver open={panel} onOpenChange={setPanel} title="Run detail" expandable>
      panel body
      <Dialog open={dialog} onOpenChange={setDialog} title="Confirm cancel" />
    </SlideOver>
  );
}

describe("SlideOver", () => {
  it("closes only the top layer on Escape", async () => {
    render(<Nested />);
    expect(screen.getByRole("dialog", { name: "Confirm cancel" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Confirm cancel" })).not.toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Run detail" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Run detail" })).not.toBeInTheDocument();
  });

  it("expands to full width", async () => {
    render(
      <SlideOver open onOpenChange={() => undefined} title="Policy" expandable>
        body
      </SlideOver>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Expand panel" }));
    expect(screen.getByRole("dialog")).toHaveAttribute("data-expanded", "true");
    expect(screen.getByRole("button", { name: "Collapse panel" })).toHaveAttribute("aria-pressed", "true");
  });
});
