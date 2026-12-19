import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Table2 } from "lucide-react";
import { CommandPalette, type CommandItem } from "./command-palette";
import { CommandSearchContext, type CommandSearchSource } from "./command-search";

function source(answer: (q: string) => CommandItem[]): CommandSearchSource & { asked: string[] } {
  const asked: string[] = [];
  return {
    group: "Objects",
    asked,
    async search(q) {
      asked.push(q);
      return answer(q);
    },
  };
}

describe("CommandPalette with a search source", () => {
  it("asks the source once the query is long enough and lists its items unfiltered", async () => {
    const objects = source((q) => [{ id: `o:${q}`, label: "main.sales.orders", group: "Objects", href: "/w/x/catalog/main/sales/orders", icon: Table2, hint: "Table" }]);
    const user = userEvent.setup();
    render(
      <CommandSearchContext.Provider value={objects}>
        <CommandPalette open onOpenChange={() => undefined} items={[{ id: "nav:jobs", label: "Jobs", group: "Go to", href: "/w/x/jobs" }]} recent={[]} />
      </CommandSearchContext.Provider>,
    );
    const box = screen.getByRole("combobox", { name: "Search objects, pages and actions" });
    await user.type(box, "o");
    expect(objects.asked).toEqual([]);
    await user.type(box, "rd");
    const group = await screen.findByRole("group", { name: "Objects" });
    expect(within(group).getByRole("option", { name: /main\.sales\.orders/ })).toBeInTheDocument();
    expect(objects.asked.at(-1)).toBe("ord");
    // The source's items are not filtered again by the local words.
    expect(screen.queryByRole("group", { name: "Go to" })).not.toBeInTheDocument();
  });

  it("says when the source fails instead of showing nothing", async () => {
    const broken: CommandSearchSource = { group: "Objects", search: () => Promise.reject(new Error("down")) };
    const user = userEvent.setup();
    render(
      <CommandSearchContext.Provider value={broken}>
        <CommandPalette open onOpenChange={() => undefined} items={[]} recent={[]} />
      </CommandSearchContext.Provider>,
    );
    await user.type(screen.getByRole("combobox"), "orders");
    expect(await screen.findByText("Objects search is not available right now.")).toBeInTheDocument();
  });
});
