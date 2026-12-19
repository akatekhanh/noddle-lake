import { screen } from "@testing-library/react";
import { renderWithProviders } from "@/test/render";
import { AiCostBadge } from "./ai-cost-badge";

describe("AI cost badge", () => {
  it("is absent without AI calls and explains the row guard with them", async () => {
    const { rerender, user } = renderWithProviders(<AiCostBadge functions={[]} />);
    expect(document.querySelector("[data-ai-cost-badge]")).toBeNull();
    rerender(<AiCostBadge functions={["ai_gen", "vector_search"]} />);
    await user.hover(screen.getByText("Calls AI functions"));
    const tip = await screen.findByRole("tooltip");
    expect(tip).toHaveTextContent("ai_gen, vector_search");
    expect(tip).toHaveTextContent("SELECT ai_gen(x) FROM (SELECT x FROM t LIMIT 10)");
  });

  it("names vector search alone, and asks for a warehouse over marts", () => {
    const { rerender } = renderWithProviders(<AiCostBadge functions={["vector_search"]} />);
    expect(screen.getByText("Calls vector search")).toBeInTheDocument();
    rerender(<AiCostBadge functions={["ai_gen"]} marts />);
    expect(screen.getByText("AI functions need a SQL warehouse")).toBeInTheDocument();
  });
});
