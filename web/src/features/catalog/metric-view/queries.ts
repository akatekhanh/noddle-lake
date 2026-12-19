import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { refreshAfterWrite } from "@/lib/api/query-client";
import {
  createMetricView,
  deleteMetricView,
  getMetricView,
  updateMetricView,
  type CreateMetricView,
  type UpdateMetricView,
} from "@/lib/api/endpoints/metric-views";
import { catalogKeys } from "../queries";

// Query keys and hooks of metric views. A metric view's cache lives under
// its table key (["table", name, ...]), so dropping the table subtree drops
// it too; the SQL editor reads the same key for completion.
export const metricViewKeys = {
  detail: (name: string) => ["table", name, "metric-view"] as const,
};

/** Shared options: the catalog page and SQL completion use one cache entry. */
export function metricViewQuery(name: string) {
  return { queryKey: metricViewKeys.detail(name), queryFn: () => getMetricView(name) };
}

export function useMetricView(name: string, enabled = true) {
  return useQuery({ ...metricViewQuery(name), enabled });
}

/** Creates one; the schema's table listings refresh (metric views are listed with the tables). */
export function useCreateMetricView() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateMetricView) => createMetricView(body),
    onSuccess: (view) => {
      client.setQueryData(metricViewKeys.detail(view.full_name), view);
      return refreshAfterWrite(client, catalogKeys.tables(view.catalog_name, view.schema_name));
    },
  });
}

export function useUpdateMetricView(name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateMetricView) => updateMetricView(name, body),
    onSuccess: (view) => {
      client.setQueryData(metricViewKeys.detail(name), view);
      void refreshAfterWrite(client, catalogKeys.table(name));
    },
  });
}

export function useDeleteMetricView(name: string, catalog: string, schema: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => deleteMetricView(name),
    onSuccess: () => {
      client.removeQueries({ queryKey: ["table", name] });
      return refreshAfterWrite(client, catalogKeys.tables(catalog, schema));
    },
  });
}
