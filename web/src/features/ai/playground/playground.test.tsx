import { screen, within } from "@testing-library/react";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { db } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import { PlaygroundPage } from "./playground-page";
import { requestMessages } from "./use-chat";

describe("PlaygroundPage", () => {
  it("offers only endpoints the caller can query with a chat task", async () => {
    seedServingEndpoint("support-bot");
    seedServingEndpoint("embedder", {}, { served_entities: [{ name: "e", entity_name: "openai", external_model: { connection: "openai", provider_model: "emb", task: "embeddings" } }] });
    seedServingEndpoint("view-only", { creator: "carol" });
    ai.current.levels["ann:view-only"] = "CAN_VIEW";
    const { user } = renderWithProviders(<PlaygroundPage />, { url: "/w/default/playground" });
    await user.click(await screen.findByRole("combobox", { name: "Endpoint" }));
    const options = (await screen.findAllByRole("option")).map((o) => o.textContent);
    expect(options).toEqual(["support-bot"]);
  });

  it("streams the answer through the AI gateway, shows token counts and keeps the conversation only in memory", async () => {
    seedServingEndpoint("support-bot");
    const { user } = renderWithProviders(<PlaygroundPage />, { url: "/w/default/playground" });
    await user.type(await screen.findByLabelText("System prompt"), "Be brief.");
    const temperature = screen.getByLabelText("Temperature");
    await user.clear(temperature);
    await user.type(temperature, "0.2");
    await user.type(screen.getByLabelText("Message"), "Hi there{enter}");

    const conversation = await screen.findByRole("list", { name: "Conversation" });
    expect(within(conversation).getByRole("listitem", { name: "You" })).toHaveTextContent("Hi there");
    const answer = within(conversation).getByRole("listitem", { name: "Assistant" });
    expect(await within(answer).findByText("Hello from the gateway.")).toBeInTheDocument();
    expect(await within(answer).findByText("12 tokens in, 4 out")).toBeInTheDocument();

    const call = ai.current.calls.find((c) => c.op === "createChatCompletion");
    expect(call).toMatchObject({
      name: "support-bot",
      body: { model: "support-bot", stream: true, temperature: 0.2, max_tokens: 512, messages: [{ role: "system", content: "Be brief." }, { role: "user", content: "Hi there" }] },
    });
    expect(call?.token).toBe(db.current.dataTokens[0]);
    // The conversation went only to the gateway (no metastore client header), never to browser storage.
    const aiCalls = db.current.requests.filter((r) => r.path.includes("/ai/"));
    expect(aiCalls).toEqual([{ path: "/api/1.0/ai/v1/chat/completions", workspace: null }]);
    expect(JSON.stringify({ ...window.localStorage })).not.toContain("Hi there");

    // The follow-up carries the history.
    await user.type(screen.getByLabelText("Message"), "And again?{enter}");
    expect(await within(conversation).findAllByText("Hello from the gateway.")).toHaveLength(2);
    const second = ai.current.calls.filter((c) => c.op === "createChatCompletion")[1]!;
    expect((second.body as { messages: unknown[] }).messages).toHaveLength(4);

    await user.click(screen.getByRole("button", { name: "Clear" }));
    expect(screen.getByText("No messages yet.")).toBeInTheDocument();
  });

  it("shows a refused call inline on the answer", async () => {
    seedServingEndpoint("support-bot");
    ai.current.force = { status: 429, code: "RESOURCE_EXHAUSTED", message: "rate limit of support-bot reached" };
    const { user } = renderWithProviders(<PlaygroundPage />, { url: "/w/default/playground" });
    await user.type(await screen.findByLabelText("Message"), "Hi{enter}");
    expect(await screen.findByText("rate limit of support-bot reached")).toBeInTheDocument();
    // The failed answer shows only the error, no empty answer bubble.
    const answer = within(screen.getByRole("list", { name: "Conversation" })).getByRole("listitem", { name: "Assistant" });
    expect(answer.children).toHaveLength(1);
    expect(within(answer).getByRole("alert")).toBeInTheDocument();
  });

  it("leaves failed and empty answers out of the history it sends", () => {
    expect(
      requestMessages("", [
        { id: 1, role: "user", content: "a" },
        { id: 2, role: "assistant", content: "", error: new Error("x") },
        { id: 3, role: "user", content: "b" },
      ]),
    ).toEqual([
      { role: "user", content: "a" },
      { role: "user", content: "b" },
    ]);
  });
});
