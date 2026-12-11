import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ApiError } from "@/lib/api/errors";
import { ConfirmDialog } from "./confirm-dialog";

describe("ConfirmDialog", () => {
  it("confirms or cancels explicitly", async () => {
    const onConfirm = vi.fn();
    const onOpenChange = vi.fn();
    render(<ConfirmDialog open onOpenChange={onOpenChange} title="Revoke" description="bob loses SELECT" confirmLabel="Revoke" onConfirm={onConfirm} />);
    await userEvent.click(screen.getByRole("button", { name: "Revoke" }));
    expect(onConfirm).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("shows a server error inline", () => {
    const error = new ApiError(403, { error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: you need MANAGE" });
    render(<ConfirmDialog open onOpenChange={() => undefined} title="Revoke" description="x" confirmLabel="Revoke" onConfirm={() => undefined} error={error} />);
    expect(screen.getByRole("alert")).toHaveTextContent("you need MANAGE");
  });
});
