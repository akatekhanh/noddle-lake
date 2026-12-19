import { render } from "@testing-library/react";
import { ObjectIcon, objectKindLabel, securableIconKind } from "./object-icon";

describe("ObjectIcon", () => {
  it("draws the kind's tint, on a soft tile when asked", () => {
    const { container } = render(<ObjectIcon kind="table" tile />);
    const icon = container.querySelector('[data-object-kind="table"]')!;
    expect(icon).toHaveAttribute("aria-hidden", "true");
    expect(icon.querySelector(".bg-obj-table-soft")).not.toBeNull();
    expect(icon.querySelector("svg")).toHaveClass("text-obj-table");
  });

  it("keeps untinted kinds muted, and fades a browse-only icon with a lock badge", () => {
    const { container } = render(
      <>
        <ObjectIcon kind="connection" />
        <ObjectIcon kind="schema" browseOnly label="Schema, browse only" />
      </>,
    );
    expect(container.querySelector('[data-object-kind="connection"] svg')).toHaveClass("text-muted");
    const schema = container.querySelector('[data-object-kind="schema"]')!;
    expect(schema).toHaveAttribute("role", "img");
    expect(schema).toHaveAccessibleName("Schema, browse only");
    expect(schema.querySelector("svg")).toHaveClass("opacity-50");
    expect(schema.querySelector("[data-object-lock]")).not.toBeNull();
  });

  it("maps securable types to icon kinds", () => {
    expect(securableIconKind("registered_model")).toBe("model");
    expect(securableIconKind("external_location")).toBe("location");
    expect(securableIconKind("storage_credential")).toBe("credential");
    expect(securableIconKind("TABLE")).toBe("table");
    expect(securableIconKind("share")).toBeNull();
    expect(objectKindLabel("materialized_view")).toBe("Materialized view");
  });
});
