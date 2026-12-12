// MSW handlers for metastores: getMetastoreSummary (any caller) and the
// account console's listMetastores, getMetastore and updateMetastore
// (account admins), over db.metastores.
import { http, HttpResponse } from "msw";
import type { MetastoreInfo, UpdateMetastore } from "@/lib/api/types";
import { db } from "./fake-db";
import { caller } from "./fake-metastore";

const UC = "*/api/2.1/unity-catalog";

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

const isAdmin = () => db.current.accountAdmins.includes(caller.principal);

/** A metastore as the API returns it: every fake workspace is attached to the first one. */
function view(metastore: MetastoreInfo, index: number): MetastoreInfo {
  return { ...metastore, workspaces: index === 0 ? db.current.workspaces.map((w) => ({ id: w.id, name: w.name })) : metastore.workspaces };
}

export const fakeMetastoreInfoHandlers = [
  http.get(`${UC}/metastore_summary`, () => {
    const first = db.current.metastores[0];
    return first ? HttpResponse.json({ metastore_id: first.metastore_id, name: first.name }) : error(404, "NOT_FOUND", "no metastore");
  }),
  http.get(`${UC}/metastores`, () =>
    isAdmin() ? HttpResponse.json({ metastores: db.current.metastores.map(view) }) : error(403, "PERMISSION_DENIED", "account admins only"),
  ),
  http.get(`${UC}/metastores/:id`, ({ params }) => {
    if (!isAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    const index = db.current.metastores.findIndex((m) => m.metastore_id === params.id);
    return index < 0 ? error(404, "NOT_FOUND", "no such metastore") : HttpResponse.json(view(db.current.metastores[index]!, index));
  }),
  http.patch(`${UC}/metastores/:id`, async ({ params, request }) => {
    if (!isAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    const index = db.current.metastores.findIndex((m) => m.metastore_id === params.id);
    if (index < 0) return error(404, "NOT_FOUND", "no such metastore");
    const change = (await request.json()) as UpdateMetastore;
    const metastore = db.current.metastores[index]!;
    if (change.owner !== undefined) metastore.owner = change.owner;
    if (change.external_access_enabled !== undefined) metastore.external_access_enabled = change.external_access_enabled;
    metastore.updated_at = Date.now();
    return HttpResponse.json(view(metastore, index));
  }),
];
