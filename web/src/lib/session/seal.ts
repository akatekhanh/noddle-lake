// Sealed values of the web server (architecture.yaml#web_app.auth.session):
// AES-256-GCM under LAKE_WEB_SESSION_KEY, with a purpose as associated data
// so a value sealed for one use (a session cookie, a handoff code, the
// sign-in state) never opens as another. Server-only (node:crypto).
//
// Format: base64url(iv[12] | ciphertext | tag[16]).
// The key is SHA-256 of LAKE_WEB_SESSION_KEY (any length; dev/bootstrap.sh
// --write generates 32 random bytes); unset, LAKE_WEB_SESSION_SECRET, else a
// random key per server process (every session ends at restart). Never logged.
import { createCipheriv, createDecipheriv, createHash, randomBytes } from "node:crypto";

export type Purpose = "session:account" | "session:staff" | "handoff" | "oidc:start" | "oidc:flow" | "oidc:pending";

const IV = 12;
const TAG = 16;

export function deriveKey(material: string): Buffer {
  return createHash("sha256").update(material, "utf8").digest();
}

export function sealWith(key: Buffer, purpose: Purpose, value: unknown): string {
  const iv = randomBytes(IV);
  const cipher = createCipheriv("aes-256-gcm", key, iv);
  cipher.setAAD(Buffer.from(purpose, "utf8"));
  const body = Buffer.concat([cipher.update(JSON.stringify(value), "utf8"), cipher.final()]);
  return Buffer.concat([iv, body, cipher.getAuthTag()]).toString("base64url");
}

/** The value sealed for `purpose`, or null when it is malformed, tampered with or sealed for something else. */
export function unsealWith(key: Buffer, purpose: Purpose, sealed: string | null | undefined): unknown {
  if (!sealed) return null;
  try {
    const raw = Buffer.from(sealed, "base64url");
    if (raw.length < IV + TAG + 2) return null;
    const decipher = createDecipheriv("aes-256-gcm", key, raw.subarray(0, IV));
    decipher.setAAD(Buffer.from(purpose, "utf8"));
    decipher.setAuthTag(raw.subarray(raw.length - TAG));
    const plain = Buffer.concat([decipher.update(raw.subarray(IV, raw.length - TAG)), decipher.final()]);
    return JSON.parse(plain.toString("utf8")) as unknown;
  } catch {
    return null;
  }
}

// One key per server process, shared by the proxy and every route bundle.
const KEY = Symbol.for("noddle-lake.web.session-key");

function key(): Buffer {
  const holder = globalThis as typeof globalThis & { [KEY]?: Buffer };
  if (!holder[KEY]) {
    const configured = (process.env.LAKE_WEB_SESSION_KEY ?? process.env.LAKE_WEB_SESSION_SECRET ?? "").trim();
    holder[KEY] = configured ? deriveKey(configured) : randomBytes(32);
  }
  return holder[KEY];
}

export function seal(purpose: Purpose, value: unknown): string {
  return sealWith(key(), purpose, value);
}

export function unseal(purpose: Purpose, sealed: string | null | undefined): unknown {
  return unsealWith(key(), purpose, sealed);
}

/** A random URL-safe string of `bytes` bytes (state ids, nonces, PKCE verifiers). */
export function randomToken(bytes = 32): string {
  return randomBytes(bytes).toString("base64url");
}
