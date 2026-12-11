// Browser side of the dev sign-in route (src/app/auth/session/route.ts).

export async function startSession(principal: string): Promise<void> {
  const response = await fetch("/auth/session", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ principal }),
  });
  if (!response.ok) {
    const body = (await response.json().catch(() => ({}))) as { message?: string };
    throw new Error(body.message ?? "Could not sign in.");
  }
}

/** Clears the cookie and reloads, which drops every cached query of the old identity. */
export async function endSession(): Promise<void> {
  await fetch("/auth/session", { method: "DELETE" });
  // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- a full page load drops every cached query of the old identity
  window.location.assign("/sign-in");
}
