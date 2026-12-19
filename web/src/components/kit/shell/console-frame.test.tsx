import { screen, within } from "@testing-library/react";
import { Library, Settings2 } from "lucide-react";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ConsoleFrame } from "./console-frame";
import { readRecent, recordRecent } from "./recent-items";
import type { NavItem } from "./types";

const items: NavItem[] = [
  { id: "catalog", label: "Catalog", href: "/w/default/catalog", icon: Library, group: "Data" },
  { id: "settings", label: "Settings", href: "/w/default/settings", icon: Settings2, group: "Workspace" },
];

describe("ConsoleFrame", () => {
  it("has a skip link, a top bar and a single main scroll container", () => {
    renderWithProviders(<ConsoleFrame consoleName="default" items={items} user={<span>me</span>}>body</ConsoleFrame>, { url: "/w/default/catalog", workspace: null });
    expect(screen.getByRole("link", { name: "Skip to content" })).toHaveAttribute("href", "#main");
    expect(screen.getByRole("main")).toHaveTextContent("body");
    expect(screen.getByRole("button", { name: /Search and jump to/ })).toBeInTheDocument();
    expect(screen.getByText("me")).toBeInTheDocument();
  });

  it("opens the command palette with Ctrl+K, filters it and navigates", async () => {
    const onSignOut = vi.fn();
    const { user } = renderWithProviders(
      <ConsoleFrame consoleName="default" items={items} commands={[{ id: "out", label: "Sign out", group: "Actions", onSelect: onSignOut }]}>
        body
      </ConsoleFrame>,
      { url: "/w/default/catalog", workspace: null },
    );
    await user.keyboard("{Control>}k{/Control}");
    const input = await screen.findByRole("combobox", { name: "Search pages and actions" });
    await user.type(input, "sett");
    const list = screen.getByRole("listbox");
    expect(within(list).getAllByRole("option")).toHaveLength(1);
    await user.keyboard("{Enter}");
    expect(currentUrl().pathname).toBe("/w/default/settings");
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /Search and jump to/ }));
    await user.type(await screen.findByRole("combobox"), "sign");
    await user.keyboard("{Enter}");
    expect(onSignOut).toHaveBeenCalledOnce();
  });

  it("records deeper paths as recent items and lists them first in the palette", async () => {
    const { user } = renderWithProviders(
      <ConsoleFrame consoleName="default" items={items} recentScope="t1">
        body
      </ConsoleFrame>,
      { url: "/w/default/catalog/sales/orders", workspace: null },
    );
    expect(readRecent("t1")[0]).toMatchObject({ href: "/w/default/catalog/sales/orders", label: "Catalog / sales / orders", area: "catalog" });
    recordRecent("t1", { href: "/w/default/catalog/sales/orders", label: "sales.orders", kind: "Table" });
    await user.keyboard("{Meta>}k{/Meta}");
    const recent = await screen.findByRole("group", { name: "Recent" });
    expect(within(recent).getByRole("option", { name: /sales\.orders/ })).toBeInTheDocument();
  });
});
