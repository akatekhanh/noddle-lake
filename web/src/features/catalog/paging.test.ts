import { fillPage, LIST_PAGE_SIZE, MAX_HOPS } from "./paging";

/** A server whose pages hold `sizes[i]` visible rows each (AC-LIST-01: filtered pages may be short or empty). */
function server(sizes: number[]) {
  const calls: (string | undefined)[] = [];
  const fetchPage = async (token: string | undefined, max: number) => {
    calls.push(token);
    expect(max).toBe(LIST_PAGE_SIZE);
    const index = token ? Number(token) : 0;
    const items = Array.from({ length: sizes[index] ?? 0 }, (_, i) => `${index}-${i}`);
    return { items, next: index + 1 < sizes.length ? String(index + 1) : undefined };
  };
  return { calls, fetchPage };
}

describe("fillPage", () => {
  it("stops after one request when the page is full", async () => {
    const { calls, fetchPage } = server([50, 50]);
    const page = await fillPage(fetchPage, undefined);
    expect(page.items).toHaveLength(50);
    expect(page.next).toBe("1");
    expect(calls).toEqual([undefined]);
  });

  it("follows empty and short pages until it has a page of rows", async () => {
    const { calls, fetchPage } = server([0, 0, 30, 30, 5]);
    const page = await fillPage(fetchPage, undefined);
    expect(page.items).toHaveLength(60);
    expect(page.next).toBe("4");
    expect(calls).toEqual([undefined, "1", "2", "3"]);
  });

  it("gives up after MAX_HOPS requests and keeps the token for Load more", async () => {
    const { calls, fetchPage } = server(Array.from({ length: 20 }, () => 0));
    const page = await fillPage(fetchPage, "2");
    expect(page.items).toEqual([]);
    expect(calls).toHaveLength(MAX_HOPS);
    expect(page.next).toBe(String(2 + MAX_HOPS));
  });

  it("ends at the last page", async () => {
    const { fetchPage } = server([3]);
    expect(await fillPage(fetchPage, undefined)).toEqual({ items: ["0-0", "0-1", "0-2"], next: undefined });
  });
});
