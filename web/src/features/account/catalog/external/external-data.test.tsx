import { screen, within } from "@testing-library/react";
import { db, testMetastore } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { ucObjects } from "@/test/msw/fake-uc-objects";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { MetastoreDetail } from "../metastore-detail";

const ID = testMetastore().metastore_id;
const BASE = `/account/catalog/${ID}?tab=external`;

function open(url = BASE) {
  return renderWithProviders(<MetastoreDetail id={ID} />, { url, workspace: null, principal: "root" });
}

describe("Account console > Catalog > External data", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("creates a storage credential whose keys are sent once and never shown", async () => {
    const { user } = open();
    expect(await screen.findByText("No storage credentials yet")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Create credential" }));
    const dialog = screen.getByRole("dialog", { name: "Create storage credential" });
    await user.type(within(dialog).getByLabelText("Name"), "dev_keys");
    await user.click(within(dialog).getByRole("combobox", { name: "Kind" }));
    await user.click(await screen.findByRole("option", { name: /Access key/ }));
    await user.type(within(dialog).getByLabelText("Access key id"), "AKIDEV");
    await user.type(within(dialog).getByLabelText("Secret access key"), "s3cr3t");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Storage credential dev_keys created.")).toBeInTheDocument();
    expect(ucObjects.current.secretsSent["storage_credential:dev_keys"]).toEqual({ access_key_id: "AKIDEV", secret_access_key: "s3cr3t" });
    expect(currentUrl().searchParams.get("item")).toBe("dev_keys");
    const panel = await screen.findByRole("dialog", { name: "dev_keys" });
    expect(await within(panel).findByText("Access key (write-only, never shown)")).toBeInTheDocument();
    expect(panel).not.toHaveTextContent("s3cr3t");
    expect(await within(panel).findByRole("heading", { name: "Grants" })).toBeInTheDocument();
  });

  it("creates an external location on a credential and keeps Test connection as a placeholder", async () => {
    const { user } = open();
    await user.click(await screen.findByRole("button", { name: "Create credential" }));
    let dialog = screen.getByRole("dialog", { name: "Create storage credential" });
    await user.type(within(dialog).getByLabelText("Name"), "lake_role");
    await user.type(within(dialog).getByLabelText("Role"), "arn:aws:iam::000000000000:role/lake");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Storage credential lake_role created.")).toBeInTheDocument();
    await user.keyboard("{Escape}");

    await user.click(screen.getByRole("tab", { name: "External locations" }));
    expect(currentUrl().searchParams.get("section")).toBe("external_location");
    await user.click(await screen.findByRole("button", { name: "Create location" }));
    dialog = screen.getByRole("dialog", { name: "Create external location" });
    await user.type(within(dialog).getByLabelText("Name"), "partner");
    await user.type(within(dialog).getByLabelText("URL"), "s3://partner/landing");
    await user.click(within(dialog).getByRole("combobox", { name: "Storage credential" }));
    await user.click(await screen.findByRole("option", { name: "lake_role" }));
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("External location partner created.")).toBeInTheDocument();
    const panel = await screen.findByRole("dialog", { name: "partner" });
    expect(await within(panel).findByRole("button", { name: "Test connection" })).toBeDisabled();
  });

  it("creates an OpenAI-compatible connection: options to the metastore, the API key to a workspace's data plane", async () => {
    const { user } = open(`${BASE}&section=connection`);
    await user.click(await screen.findByRole("button", { name: "Create connection" }));
    const dialog = screen.getByRole("dialog", { name: "Create connection" });
    await user.type(within(dialog).getByLabelText("Name"), "provider");
    await user.click(within(dialog).getByRole("combobox", { name: "Type" }));
    await user.click(await screen.findByRole("option", { name: "OpenAI-compatible model provider" }));
    await user.type(within(dialog).getByLabelText("Base URL"), "https://provider.example.com/v1");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(within(dialog).getByText("Enter the api key.")).toBeInTheDocument();
    expect(within(dialog).getByLabelText("API key")).toHaveAttribute("type", "password");
    expect(await within(dialog).findByRole("combobox", { name: "Store secrets in" })).toHaveTextContent("default");
    await user.type(within(dialog).getByLabelText("API key"), "sk-test");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Connection provider created. Its secret options are stored in the data plane of default.")).toBeInTheDocument();
    // The metastore never sees the key; the gateway got it with a data token minted in "default".
    expect(ucObjects.current.creates.at(-1)?.body.options).toEqual({ base_url: "https://provider.example.com/v1" });
    expect(ucObjects.current.connections[0]!.options).toEqual({ base_url: "https://provider.example.com/v1" });
    expect(ucObjects.current.secretsSent["connection:provider"]).toEqual({ api_key: "sk-test" });
    expect(db.current.requests.find((r) => r.path === "/api/1.0/lake/data-tokens")?.workspace).toBe("default");
    const panel = await screen.findByRole("dialog", { name: "provider" });
    expect(await within(panel).findByText(/api key - write-only/)).toBeInTheDocument();
    expect(panel).not.toHaveTextContent("sk-test");
  });

  it("says a connection was created without its secret when the data plane fails, and offers Set secret", async () => {
    ucObjects.current.connectionSecretFailure = { status: 400, code: "INVALID_PARAMETER_VALUE", message: "secret store not configured" };
    const { user } = open(`${BASE}&section=connection`);
    await user.click(await screen.findByRole("button", { name: "Create connection" }));
    const dialog = screen.getByRole("dialog", { name: "Create connection" });
    await user.type(within(dialog).getByLabelText("Name"), "pg");
    await user.type(within(dialog).getByLabelText("Host"), "db.internal");
    await user.type(within(dialog).getByLabelText("Port"), "5432");
    await user.type(within(dialog).getByLabelText("User"), "app");
    await user.type(within(dialog).getByLabelText("Password"), "pw1");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await within(dialog).findByText(/was created without its secret options/)).toBeInTheDocument();
    expect(within(dialog).getByRole("alert")).toHaveTextContent("secret store not configured");
    expect(ucObjects.current.connections.map((c) => c.name)).toEqual(["pg"]);
    expect(within(dialog).getByLabelText("Name")).toBeDisabled();

    ucObjects.current.connectionSecretFailure = null;
    await user.click(within(dialog).getByRole("button", { name: "Set secret" }));
    expect(await screen.findByText("Connection pg created. Its secret options are stored in the data plane of default.")).toBeInTheDocument();
    expect(ucObjects.current.secretsSent["connection:pg"]).toEqual({ password: "pw1" });
    expect(ucObjects.current.connections).toHaveLength(1);
    expect(currentUrl().searchParams.get("item")).toBe("pg");
  });

  it("edits a connection's options and sets its secret from the detail", async () => {
    ucObjects.current.connections.push({ name: "pg", full_name: "pg", owner: "root", connection_type: "POSTGRESQL", options: { host: "old.internal", port: "5432", user: "app" } });
    const { user } = open(`${BASE}&section=connection&item=pg`);
    const panel = await screen.findByRole("dialog", { name: "pg" });
    await user.click(await within(panel).findByRole("button", { name: "Edit" }));
    let dialog = screen.getByRole("dialog", { name: "Edit connection" });
    expect(within(dialog).queryByLabelText("Password")).not.toBeInTheDocument();
    await user.clear(within(dialog).getByLabelText("Host"));
    await user.type(within(dialog).getByLabelText("Host"), "new.internal");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Connection pg updated.")).toBeInTheDocument();
    expect(ucObjects.current.connections[0]!.options).toEqual({ host: "new.internal", port: "5432", user: "app" });

    await user.click(within(panel).getByRole("button", { name: "Set secret" }));
    dialog = screen.getByRole("dialog", { name: "Set secret" });
    await user.click(within(dialog).getByRole("button", { name: "Set secret" }));
    expect(within(dialog).getByText("Enter the password.")).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Password"), "pw2");
    await user.click(within(dialog).getByRole("button", { name: "Set secret" }));
    expect(await screen.findByText("Secret options of pg stored in the data plane of default.")).toBeInTheDocument();
    expect(ucObjects.current.secretsSent["connection:pg"]).toEqual({ password: "pw2" });
    expect(ucObjects.current.connectionSecretPuts.at(-1)?.token).toMatch(/^token-/);
  });

  it("deletes a service credential after a confirmation", async () => {
    ucObjects.current.serviceCredentials.push({ name: "billing_api", full_name: "billing_api", owner: "root", purpose: "SERVICE", role_arn: "arn:aws:iam::000000000000:role/billing" });
    const { user } = open(`${BASE}&section=service_credential&item=billing_api`);
    const panel = await screen.findByRole("dialog", { name: "billing_api" });
    await user.click(await within(panel).findByRole("button", { name: "Delete" }));
    const confirm = screen.getByRole("dialog", { name: "Delete service credential" });
    await user.click(within(confirm).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Service credential billing_api deleted.")).toBeInTheDocument();
    expect(ucObjects.current.serviceCredentials).toEqual([]);
    expect(db.current.requests.some((r) => r.path === "/api/2.1/unity-catalog/credentials/billing_api")).toBe(true);
  });
});
