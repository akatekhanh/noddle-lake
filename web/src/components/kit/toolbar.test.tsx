import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Toolbar } from "./toolbar";

describe("Toolbar", () => {
  it("reports filter input and renders actions", async () => {
    const onChange = vi.fn();
    render(
      <Toolbar search={{ value: "", onChange, placeholder: "Filter catalogs" }}>
        <button>New</button>
      </Toolbar>,
    );
    await userEvent.type(screen.getByRole("searchbox", { name: "Filter catalogs" }), "s");
    expect(onChange).toHaveBeenCalledWith("s");
    expect(screen.getByRole("button", { name: "New" })).toBeInTheDocument();
  });
});
