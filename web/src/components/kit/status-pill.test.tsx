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

  it("renders a glyph and a label, never colour alone", () => {
    render(<StatusPill status="FAILED" />);
    const pill = screen.getByText("Failed");
    expect(pill).toHaveAttribute("data-status", "failed");
    expect(pill.querySelector("svg")).not.toBeNull();
  });

  it("marks live states with the pulsing ember dot, still when pulse is off", () => {
    const { rerender } = render(<StatusPill status="RUNNING" />);
    const dot = () => screen.getByText("Running").querySelector("[data-glyph=live] > span")!;
    expect(dot().className).toContain("animate-live");
    rerender(<StatusPill status="RUNNING" pulse={false} variant="plain" />);
    expect(dot().className).not.toContain("animate-live");
  });
});
