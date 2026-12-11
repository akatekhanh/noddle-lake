import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Dialog } from "./dialog";

describe("Dialog", () => {
  it("renders title, body and footer and closes on Escape", async () => {
    const onOpenChange = vi.fn();
    render(
      <Dialog open onOpenChange={onOpenChange} title="Create catalog" footer={<button>Create</button>}>
        body
      </Dialog>,
    );
    expect(screen.getByRole("dialog", { name: "Create catalog" })).toHaveTextContent("body");
    await userEvent.keyboard("{Escape}");
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });
});
