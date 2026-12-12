import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { clearDataTokens } from "@/lib/gateway/data-token";
import { resetFakeAi } from "./msw/fake-ai";
import { resetFakeBilling } from "./msw/fake-billing";
import { resetFakeGateway } from "./msw/fake-gateway";
import { resetFakeIdentity } from "./msw/fake-identity";
import { resetFakeMetastore } from "./msw/fake-metastore";
import { resetFakePermissions } from "./msw/fake-permissions";
import { resetFakeSettings } from "./msw/fake-settings";
import { resetFakeUcObjects } from "./msw/fake-uc-objects";
import { server } from "./msw/server";
import { setTestUrl } from "./navigation-mock";

vi.mock("next/navigation", () => import("./navigation-mock"));
vi.mock("next/link", () => import("./link-mock"));

// jsdom gaps that Radix primitives touch.
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.releasePointerCapture ??= () => undefined;
Element.prototype.scrollIntoView ??= () => undefined;
window.matchMedia ??= ((query: string) => ({
  matches: false,
  media: query,
  onchange: null,
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
  addListener: () => undefined,
  removeListener: () => undefined,
  dispatchEvent: () => false,
})) as typeof window.matchMedia;

// Node's own experimental localStorage can shadow jsdom's with an unusable
// object; give every test a plain in-memory Storage.
class MemoryStorage implements Storage {
  private items = new Map<string, string>();
  get length() {
    return this.items.size;
  }
  clear() {
    this.items.clear();
  }
  getItem(key: string) {
    return this.items.get(key) ?? null;
  }
  key(index: number) {
    return [...this.items.keys()][index] ?? null;
  }
  removeItem(key: string) {
    this.items.delete(key);
  }
  setItem(key: string, value: string) {
    this.items.set(key, String(value));
  }
}
Object.defineProperty(window, "localStorage", { value: new MemoryStorage(), configurable: true });

beforeAll(() => server.listen({ onUnhandledRequest: "error" }));
afterEach(() => {
  cleanup();
  server.resetHandlers();
  resetFakeMetastore();
  resetFakeGateway();
  resetFakeUcObjects();
  resetFakeIdentity();
  resetFakePermissions();
  resetFakeSettings();
  resetFakeAi();
  resetFakeBilling();
  clearDataTokens();
  setTestUrl("/");
  window.localStorage.clear();
});
afterAll(() => server.close());
