import { screen, within } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { COMPUTE_POLICY, computeState, seedCompute } from "@/test/msw/fake-compute";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ComputePage } from "../compute-page";
import { LOCKED_NOTE } from "./engine-picker";

async function openDialog(principal = "ann") {
  const view = renderWithProviders(<ComputePage />, { url: "/w/default/compute", principal });
  await view.user.click(screen.getAllByRole("button", { name: "Create compute" })[0]!);
  const dialog = await screen.findByRole("dialog", { name: "Create compute" });
  await within(dialog).findByRole("radiogroup", { name: "Engine" });
  return { ...view, dialog };
}

async function choose(dialog: HTMLElement, user: { click: (el: Element) => Promise<void> }, field: string, option: string) {
  await user.click(within(dialog).getByRole("combobox", { name: field }));
  await user.click(await screen.findByRole("option", { name: option }));
}

describe("CreateComputeDialog", () => {
  it("creates a managed DuckDB job pool and opens it", async () => {
    const { user, dialog } = await openDialog();
    await user.type(within(dialog).getByLabelText("Name"), "etl");
    await choose(dialog, user, "Size", "Medium - 16 threads, 32 GB");
    await user.clear(within(dialog).getByLabelText("Max workers"));
    await user.type(within(dialog).getByLabelText("Max workers"), "4");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText(/Compute etl created/)).toBeInTheDocument();
    expect(computeState().creates[0]).toEqual({
      name: "etl",
      engine: "duckdb",
      kind: "job_pool",
      run_mode: "managed",
      placement: "classic",
      size: "Medium",
      max_workers: 4,
      auto_stop_minutes: 30,
    });
    const created = computeState().computes[0]!;
    expect(currentUrl().pathname).toBe(`/w/default/compute/${created.id}`);
  });

  it("shows add-on engines the account lacks as locked", async () => {
    const { user, dialog } = await openDialog();
    const spark = within(dialog).getByRole("radio", { name: "Spark" });
    expect(spark).toHaveAttribute("aria-disabled", "true");
    expect(spark).toHaveAccessibleDescription(LOCKED_NOTE);
    expect(within(dialog).getByRole("radio", { name: "Trino" })).toHaveAttribute("aria-disabled", "true");
    await user.click(spark);
    expect(within(dialog).getByRole("radio", { name: "DuckDB" })).toHaveAttribute("aria-checked", "true");
  });

  it("limits kinds to the engine's and offers Spark attached only (ADR-028)", async () => {
    db.current.account.engines = ["spark", "trino"];
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("radio", { name: "Spark" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Kind" }));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Job pool"]);
    await user.keyboard("{Escape}");

    await user.click(within(dialog).getByRole("combobox", { name: "Run mode" }));
    expect(await screen.findByRole("option", { name: "Managed (not available yet)" })).toHaveAttribute("aria-disabled", "true");
    await user.keyboard("{Escape}");
    expect(within(dialog).getByText(/Managed Spark is not available yet/)).toBeInTheDocument();
    expect(within(dialog).getByRole("combobox", { name: "Run mode" })).toHaveTextContent("Attached");
    expect(within(dialog).queryByLabelText("Max workers")).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole("radio", { name: "Trino" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Kind" }));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["SQL warehouse"]);
    await user.keyboard("{Escape}");

    await user.type(within(dialog).getByLabelText("Name"), "trino-bi");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText(/Compute trino-bi created/)).toBeInTheDocument();
    expect(computeState().creates[0]).toEqual({ name: "trino-bi", engine: "trino", kind: "sql_warehouse", run_mode: "attached" });
  });

  it("offers serverless for DuckDB only and hides it for hybrid accounts", async () => {
    db.current.account.engines = ["spark"];
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("combobox", { name: "Placement" }));
    expect(await screen.findByRole("option", { name: "Serverless" })).not.toHaveAttribute("aria-disabled");
    await user.click(screen.getByRole("option", { name: "Serverless" }));
    await user.type(within(dialog).getByLabelText("Name"), "sl");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText(/Compute sl created/)).toBeInTheDocument();
    expect(computeState().creates[0]).toMatchObject({ engine: "duckdb", placement: "serverless" });
  });

  it("hides serverless for a hybrid account, from CurrentPrincipal.deployment_mode (any member)", async () => {
    db.current.account.deployment_mode = "hybrid";
    const { dialog } = await openDialog();
    // getCurrentPrincipal arrives; placement disappears.
    await vi.waitFor(() => expect(within(dialog).queryByRole("combobox", { name: "Placement" })).not.toBeInTheDocument());
  });

  it("shows inline errors for 400, 403 and 429", async () => {
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(within(dialog).getByText("Enter a name.")).toBeInTheDocument();

    await user.type(within(dialog).getByLabelText("Name"), "big");
    await user.clear(within(dialog).getByLabelText("Max workers"));
    await user.type(within(dialog).getByLabelText("Max workers"), String(COMPUTE_POLICY.maxWorkers + 1));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Invalid value")).toBeInTheDocument();
    expect(within(dialog).getByText(/compute policies limit sizes/)).toBeInTheDocument();

    seedCompute({ max_workers: COMPUTE_POLICY.quotaWorkers });
    await user.clear(within(dialog).getByLabelText("Max workers"));
    await user.type(within(dialog).getByLabelText("Max workers"), "1");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Quota reached")).toBeInTheDocument();

    computeState().membersMayCreate = false;
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText("Permission denied")).toBeInTheDocument();
    expect(within(dialog).getByText(/needs WORKSPACE_ADMIN or the workspace setting/)).toBeInTheDocument();
  });
});
