import { render, screen } from "@testing-library/react";
import { normalizeStatus } from "./status";
import { StatusPill } from "./status-pill";

describe("status vocabulary", () => {
  it("maps raw backend states to one canonical word", () => {
    expect(normalizeStatus("SUCCEEDED")).toBe("succeeded");
    expect(normalizeStatus("canceled")).toBe("cancelled");
    expect(normalizeStatus("queued")).toBe("pending");
    expect(normalizeStatus("something new")).toBe("unknown");
    expect(normalizeStatus(null)).toBe("unknown");
  });

  it("renders an icon and a label, never colour alone", () => {
    render(<StatusPill status="RUNNING" />);
    const pill = screen.getByText("Running");
    expect(pill).toHaveAttribute("data-status", "running");
    expect(pill.querySelector("svg")).not.toBeNull();
  });
});
