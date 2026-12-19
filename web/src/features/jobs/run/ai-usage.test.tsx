import { screen, within } from "@testing-library/react";
import { seedJob } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import { JobsPage } from "../jobs-page";

const URL = "/w/default/jobs";
const BATCH = "CREATE TABLE lake.s1.answers AS SELECT id, ai_query('chat', body, '{\"fail_on_error\": false}') AS r FROM lake.s1.docs";

describe("AI function counts of a run", () => {
  it("shows rows, row errors, calls and tokens of a batch inference run", async () => {
    const job = seedJob({
      status: "succeeded",
      attempt: 1,
      finished_at: 9,
      payload: { catalog: "sales", sql: BATCH },
      ai_usage: { rows: 1200, failed_rows: 3, calls: 40, tokens: 51234 },
    });
    renderWithProviders(<JobsPage />, { url: `${URL}?run=${job.id}` });
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    const card = within(panel).getByText("AI functions").closest("section") ?? panel;
    expect(within(card as HTMLElement).getByText("Row errors")).toBeInTheDocument();
    expect(within(card as HTMLElement).getByText("1,200")).toBeInTheDocument();
    expect(within(card as HTMLElement).getByText("51,234")).toBeInTheDocument();
    expect(within(card as HTMLElement).getByText("0 % of rows")).toBeInTheDocument();
    // The hint is short enough for a tile of the narrow run panel (two columns there).
    expect(within(card as HTMLElement).getByText("incl. retries")).toBeInTheDocument();
  });

  it("marks a run that called AI functions, with its row errors, in the runs table", async () => {
    seedJob({ status: "failed", attempt: 1, finished_at: 9, payload: { catalog: "sales", sql: BATCH }, ai_usage: { rows: 3, failed_rows: 1, calls: 3, tokens: 0 } });
    renderWithProviders(<JobsPage />, { url: URL });
    const row = await screen.findByRole("row", { name: /ai_query/ });
    expect(within(row).getByText("AI functions")).toBeInTheDocument();
    expect(within(row).getByText("1 row error")).toBeInTheDocument();
  });

  it("says the counts are live while the run is active, and shows nothing for a run without AI", async () => {
    const live = seedJob({ status: "running", attempt: 1, ai_usage: { rows: 10, failed_rows: 0, calls: 1, tokens: 0 } });
    const { unmount } = renderWithProviders(<JobsPage />, { url: `${URL}?run=${live.id}` });
    const panel = await screen.findByRole("dialog", { name: /SQL run/ });
    expect(within(panel).getByText(/update while the run is active/)).toBeInTheDocument();
    expect(within(panel).getByText("not reported by the provider")).toBeInTheDocument();
    unmount();
    const plain = seedJob({ status: "succeeded", attempt: 1, finished_at: 3 });
    renderWithProviders(<JobsPage />, { url: `${URL}?run=${plain.id}` });
    const other = await screen.findByRole("dialog", { name: /SQL run/ });
    expect(within(other).queryByText("AI functions")).not.toBeInTheDocument();
  });
});
