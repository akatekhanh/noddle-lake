import { render, screen } from "@testing-library/react";
import { Field } from "./field";
import { Input } from "./input";
import { Textarea } from "./textarea";

describe("Field with Input and Textarea", () => {
  it("labels the control and shows the hint", () => {
    render(
      <Field id="name" label="Name" hint="Unique in the catalog.">
        <Input id="name" />
      </Field>,
    );
    expect(screen.getByLabelText("Name")).toBeInTheDocument();
    expect(screen.getByText("Unique in the catalog.")).toBeInTheDocument();
  });

  it("replaces the hint with an inline error", () => {
    render(
      <Field id="expr" label="Expression" hint="hint" error="Not a boolean">
        <Textarea id="expr" aria-invalid />
      </Field>,
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Not a boolean");
    expect(screen.queryByText("hint")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Expression")).toHaveAttribute("aria-invalid", "true");
  });
});
