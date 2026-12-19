import { screen, within } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { fakeQaHandlers, qaStore, resetQa, seedSpace } from "../testing/fake-qa";
import { QaSpacesPage } from "./qa-spaces-page";

describe("QaSpacesPage", () => {
  beforeEach(() => {
    resetQa();
    server.use(...fakeQaHandlers);
  });

  it("lists only spaces the caller may view, with asset count and level", async () => {
    seedSpace({ title: "Revenue", assets: [{ type: "table", full_name: "sales.core.orders" }, { type: "metric_view", full_name: "sales.core.kpis" }] });
    seedSpace({ title: "Shared ops", description: "Ops questions" }, { owner: "zed", acl: { ann: "CAN_RUN" } });
    seedSpace({ title: "Private" }, { owner: "zed" });
    caller.principal = "ann";
    renderWithProviders(<QaSpacesPage />, { url: "/w/default/qa" });
    const table = await screen.findByRole("table", { name: "Q&A spaces" });
    const revenue = (await within(table).findByText("Revenue")).closest("tr")!;
    expect(within(revenue).getByText("2")).toBeInTheDocument();
    expect(within(revenue).getByText("IS_OWNER")).toBeInTheDocument();
    const shared = within(table).getByText("Shared ops").closest("tr")!;
    expect(within(shared).getByText("CAN_RUN")).toBeInTheDocument();
    expect(within(shared).getByText("Ops questions")).toBeInTheDocument();
    expect(within(table).queryByText("Private")).not.toBeInTheDocument();
  });

  it("shows the empty state and creates a space with its assets, then opens it", async () => {
    const { user } = renderWithProviders(<QaSpacesPage />, { url: "/w/default/qa" });
    expect(await screen.findByText(/Create a space over a few tables/)).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "New space" })[0]!);
    const dialog = await screen.findByRole("dialog", { name: "New Q&A space" });
    const create = within(dialog).getByRole("button", { name: "Create space" });
    expect(create).toBeDisabled();
    await user.type(within(dialog).getByLabelText(/Title/), "Orders");
    await user.type(within(dialog).getByLabelText("Full name"), "sales.core");
    expect(within(dialog).getByText("Use catalog.schema.name.")).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Full name"), ".orders");
    await user.click(within(dialog).getByRole("button", { name: "Add" }));
    expect(within(dialog).getByText("sales.core.orders")).toBeInTheDocument();
    await user.click(create);
    await vi.waitFor(() => expect(qaStore.spaces).toHaveLength(1));
    const saved = qaStore.spaces[0]!;
    expect(saved.def).toMatchObject({ title: "Orders", assets: [{ type: "table", full_name: "sales.core.orders" }], chat_endpoint: null });
    await vi.waitFor(() => expect(currentUrl().pathname).toBe(`/w/default/qa/${saved.id}`));
  });
});
