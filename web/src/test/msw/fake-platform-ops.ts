import { http, HttpResponse } from "msw";

// Phase 11 (platform operations): quiet defaults - no notices, no usage, no
// support requests and no closure - so every console renders as before.
const API = "*/api/1.0";

export const fakePlatformOpsHandlers = [
  http.get(`${API}/lake/notices`, () => HttpResponse.json({ notices: [] })),
  http.get(`${API}/lake/account/usage`, () => HttpResponse.json({ start_time: 0, end_time: 0, rows: [] })),
  http.get(`${API}/lake/account/support-access`, () => HttpResponse.json({ requests: [] })),
  http.get(`${API}/lake/account/closure`, () => HttpResponse.json({ closure: null })),
  http.get(`${API}/platform/usage`, () => HttpResponse.json({ start_time: 0, end_time: 0, rows: [] })),
  http.get(`${API}/platform/closures`, () => HttpResponse.json({ closures: [] })),
  http.get(`${API}/platform/support-access`, () => HttpResponse.json({ requests: [] })),
  http.get(`${API}/platform/notices`, () => HttpResponse.json({ notices: [] })),
  http.get(`${API}/platform/staff`, () => HttpResponse.json({ staff: [] })),
  http.get(`${API}/platform/audit`, () => HttpResponse.json({ events: [], next_page_token: null })),
  http.get(`${API}/platform/fleet`, () => HttpResponse.json({ data_planes: [], accounts: [], releases: [] })),
];
