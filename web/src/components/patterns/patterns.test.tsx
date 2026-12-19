import { screen } from "@testing-library/react";
import { useState } from "react";
import { renderWithProviders } from "@/test/render";
import { FilterTiles } from "./filter-tiles";
import { GatedButton } from "./gated-button";
import { ListEmpty } from "./list-empty";
import { RelativeTime } from "./relative-time";
import { RunStrip } from "./run-strip";
import { useListShortcuts } from "./use-list-shortcuts";

function Tiles() {
  const [value, setValue] = useState<"failed" | null>(null);
  return (
    <>
      <FilterTiles<"failed">
        aria-label="Runs"
        value={value}
        onChange={setValue}
        tiles={[
          { value: null, label: "All", count: 5 },
          { value: "failed", label: "Failed", count: 2, alert: true },
        ]}
      />
      <span>value:{value ?? "none"}</span>
    </>
  );
}

function Shortcuts({ onNew }: { onNew: () => void }) {
  useListShortcuts({ onNew });
  return <input type="search" aria-label="Search" />;
}

describe("patterns", () => {
  it("toggles a filter tile on and off", async () => {
    const { user } = renderWithProviders(<Tiles />);
    const failed = screen.getByRole("button", { name: /Failed\s*2/ });
    expect(failed).toHaveAttribute("aria-pressed", "false");
    await user.click(failed);
    expect(screen.getByText("value:failed")).toBeInTheDocument();
    expect(failed).toHaveAttribute("aria-pressed", "true");
    await user.click(failed);
    expect(screen.getByText("value:none")).toBeInTheDocument();
  });

  it("disables a gated action and names the missing privilege", () => {
    renderWithProviders(
      <>
        <GatedButton allowed={false} reason="Needs CAN_MANAGE.">
          Delete
        </GatedButton>
        <GatedButton allowed reason="unused">
          Run
        </GatedButton>
      </>,
    );
    expect(screen.getByRole("button", { name: "Delete" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Delete" })).toHaveAccessibleDescription("Needs CAN_MANAGE.");
    expect(screen.getByRole("button", { name: "Run" })).toBeEnabled();
  });

  it("keeps a gated button disabled while access is checked, without claiming a denial, then settles", () => {
    const { rerender } = renderWithProviders(
      <GatedButton allowed checking reason="Needs CAN_MANAGE.">
        Delete
      </GatedButton>,
    );
    const pending = screen.getByRole("button", { name: "Delete" });
    expect(pending).toBeDisabled();
    expect(pending).toHaveAccessibleDescription("Checking your access...");
    expect(screen.queryByText("Needs CAN_MANAGE.")).not.toBeInTheDocument();
    rerender(
      <GatedButton allowed checking={false} reason="Needs CAN_MANAGE.">
        Delete
      </GatedButton>,
    );
    expect(screen.getByRole("button", { name: "Delete" })).toBeEnabled();
    rerender(
      <GatedButton allowed={false} checking={false} reason="Needs CAN_MANAGE.">
        Delete
      </GatedButton>,
    );
    expect(screen.getByRole("button", { name: "Delete" })).toHaveAccessibleDescription("Needs CAN_MANAGE.");
  });

  it("tells zero data from zero matches and offers create only for zero data", async () => {
    const onClear = vi.fn();
    const { user, rerender } = renderWithProviders(<ListEmpty filtered={false} noun="jobs" action={<button type="button">New job</button>} />);
    expect(screen.getByText("No jobs yet")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "New job" })).toBeInTheDocument();
    rerender(<ListEmpty filtered noun="jobs" action={<button type="button">New job</button>} onClear={onClear} />);
    expect(screen.getByText("No matches")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "New job" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(onClear).toHaveBeenCalled();
  });

  it("focuses search on / and runs onNew on n, but not while typing", async () => {
    const onNew = vi.fn();
    const { user } = renderWithProviders(<Shortcuts onNew={onNew} />);
    await user.keyboard("n");
    expect(onNew).toHaveBeenCalledTimes(1);
    await user.keyboard("/");
    expect(screen.getByRole("searchbox", { name: "Search" })).toHaveFocus();
    await user.keyboard("n");
    expect(onNew).toHaveBeenCalledTimes(1);
  });

  it("draws newest-first runs oldest left with a summary label", () => {
    renderWithProviders(
      <RunStrip
        runs={[
          { id: "r3", status: "failed" },
          { id: "r2", status: "succeeded" },
          { id: "r1", status: "succeeded" },
        ]}
      />,
    );
    expect(screen.getByRole("img", { name: "Last 3 runs: 2 succeeded, 1 failed" })).toBeInTheDocument();
  });

  it("renders a relative time with the absolute time as its label", () => {
    const now = Date.UTC(2026, 11, 19, 12);
    renderWithProviders(<RelativeTime ms={now - 3 * 60_000} now={now} />);
    const time = screen.getByText("3 min ago");
    expect(time.tagName).toBe("TIME");
    expect(time).toHaveAttribute("datetime", new Date(now - 3 * 60_000).toISOString());
  });
});
