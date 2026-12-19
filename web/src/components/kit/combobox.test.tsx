import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { Combobox } from "./combobox";

const names = (n: number, from = 0) => Array.from({ length: n }, (_, i) => `cat_${String(from + i).padStart(3, "0")}`);

/** A paged list: `pageSize` options per page, `total` on the "server". */
function Paged({ total, pageSize = 50, onLoad }: { total: number; pageSize?: number; onLoad?: () => void }) {
  const [value, setValue] = useState("");
  const [loaded, setLoaded] = useState(Math.min(pageSize, total));
  const [loading, setLoading] = useState(false);
  const loadMore = () => {
    onLoad?.();
    setLoading(true);
    setTimeout(() => {
      setLoaded((n) => Math.min(n + pageSize, total));
      setLoading(false);
    }, 0);
  };
  return (
    <>
      <Combobox
        aria-label="Catalog"
        noun="catalogs"
        placeholder="No default catalog"
        value={value}
        onValueChange={setValue}
        options={names(loaded).map((name) => ({ value: name, label: name }))}
        hasMore={loaded < total}
        loadingMore={loading}
        onLoadMore={loadMore}
      />
      <output>{value || "none"}</output>
    </>
  );
}

describe("Combobox", () => {
  it("filters the options by the typed text and picks one with the keyboard", async () => {
    const user = userEvent.setup();
    render(<Paged total={20} />);
    const input = screen.getByRole("combobox", { name: "Catalog" });
    expect(input).toHaveAttribute("placeholder", "No default catalog");
    await user.click(input);
    expect(input).toHaveAttribute("aria-expanded", "true");
    expect(screen.getAllByRole("option")).toHaveLength(20);
    await user.type(input, "_01");
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(names(10, 10));
    await user.keyboard("{ArrowDown}{Enter}");
    expect(screen.getByRole("status")).toHaveTextContent("cat_011");
    expect(input).toHaveAttribute("aria-expanded", "false");
    expect(input).toHaveValue("cat_011");
  });

  it("closes on Escape without changing the value and says when nothing matches", async () => {
    const user = userEvent.setup();
    render(<Paged total={5} />);
    const input = screen.getByRole("combobox", { name: "Catalog" });
    await user.type(input, "zzz");
    expect(screen.getByText("No catalogs match")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("none");
  });

  it("loads further pages from the Load more row", async () => {
    const user = userEvent.setup();
    render(<Paged total={120} />);
    await user.click(screen.getByRole("combobox", { name: "Catalog" }));
    expect(screen.getAllByRole("option")).toHaveLength(51);
    await user.click(screen.getByRole("option", { name: "Load more catalogs" }));
    await waitFor(() => expect(screen.getByRole("option", { name: "cat_099" })).toBeInTheDocument());
    // The list stays open; after the last page there is no Load more row.
    await user.click(screen.getByRole("option", { name: "Load more catalogs" }));
    await waitFor(() => expect(screen.getByRole("option", { name: "cat_119" })).toBeInTheDocument());
    expect(screen.queryByRole("option", { name: "Load more catalogs" })).not.toBeInTheDocument();
  });

  it("searches past the loaded pages: a search with few matches loads the next ones", async () => {
    const user = userEvent.setup();
    const onLoad = vi.fn();
    render(<Paged total={200} onLoad={onLoad} />);
    const input = screen.getByRole("combobox", { name: "Catalog" });
    await user.type(input, "cat_17");
    await waitFor(() => expect(screen.getAllByRole("option", { name: /^cat_17/ })).toHaveLength(10));
    // Pages 2 to 4 were needed (cat_170 to cat_179 sit on page 4), and no more once enough matched.
    expect(onLoad).toHaveBeenCalledTimes(3);
    await user.click(screen.getByRole("option", { name: "cat_175" }));
    expect(screen.getByRole("status")).toHaveTextContent("cat_175");
  });

  it("stops loading once the typed name matches an option exactly", async () => {
    const user = userEvent.setup();
    const onLoad = vi.fn();
    render(<Paged total={200} onLoad={onLoad} />);
    await user.type(screen.getByRole("combobox", { name: "Catalog" }), "cat_120");
    expect(await screen.findByRole("option", { name: "cat_120" })).toBeInTheDocument();
    // Pages 2 and 3; page 4 is not needed.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(onLoad).toHaveBeenCalledTimes(2);
  });

  it("is not opened while disabled", async () => {
    const user = userEvent.setup();
    render(<Combobox aria-label="Schema" value="" onValueChange={() => undefined} options={[{ value: "a", label: "a" }]} disabled />);
    await user.click(screen.getByRole("combobox", { name: "Schema" }));
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
  });
});
