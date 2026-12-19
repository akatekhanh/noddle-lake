import data from "./dev-personas.json";

// dev-personas.json is dev/seed-personas.sh's data only (no page imports it):
// every person persona is an ordinary identity-provider user with an email.
type Persona = { zone: string; principal: string; account: string | null; email?: string; signIn?: boolean };

describe("dev-personas.json", () => {
  const personas = data.personas as Persona[];

  it("gives every person an email of its account's domain and no password", () => {
    for (const p of personas.filter((x) => x.signIn !== false)) {
      const domain = p.zone === "platform" ? "staff" : (p.account ?? "dev");
      expect(p.email, p.principal).toBe(`${p.principal}@${domain}.lake.example`);
    }
    expect(JSON.stringify(data)).not.toMatch(/password"\s*:/i);
  });

  it("names each email once", () => {
    const emails = personas.flatMap((p) => (p.email ? [p.email] : []));
    expect(new Set(emails).size).toBe(emails.length);
  });
});
