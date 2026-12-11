import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ToastProvider, useToast } from "./toast";

function Trigger() {
  const { toast } = useToast();
  return <button onClick={() => toast({ title: "Privileges updated." })}>go</button>;
}

describe("Toast", () => {
  it("shows a message pushed from anywhere below the provider", async () => {
    render(
      <ToastProvider>
        <Trigger />
      </ToastProvider>,
    );
    await userEvent.click(screen.getByRole("button", { name: "go" }));
    expect(await screen.findByText("Privileges updated.")).toBeInTheDocument();
  });
});

function Burst() {
  const { toast } = useToast();
  return <button onClick={() => ["one", "two", "three"].forEach((title) => toast({ title }))}>burst</button>;
}

describe("Toast limits", () => {
  it("keeps at most two toasts on screen, newest last", async () => {
    render(
      <ToastProvider>
        <Burst />
      </ToastProvider>,
    );
    await userEvent.click(screen.getByRole("button", { name: "burst" }));
    expect(await screen.findByText("three")).toBeInTheDocument();
    expect(screen.getByText("two")).toBeInTheDocument();
    expect(screen.queryByText("one")).not.toBeInTheDocument();
  });
});
