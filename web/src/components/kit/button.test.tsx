import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Plus } from "lucide-react";
import { Button } from "./button";

describe("Button", () => {
  it("runs its action and defaults to type=button", async () => {
    const onClick = vi.fn();
    render(<Button icon={Plus} onClick={onClick}>Create</Button>);
    const button = screen.getByRole("button", { name: "Create" });
    expect(button).toHaveAttribute("type", "button");
    await userEvent.click(button);
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("is disabled and busy while loading", () => {
    render(<Button loading>Save</Button>);
    const button = screen.getByRole("button", { name: "Save" });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute("aria-busy", "true");
  });
});
