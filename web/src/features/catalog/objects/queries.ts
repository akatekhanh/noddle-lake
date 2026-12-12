import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { refreshAfterWrite } from "@/lib/api/query-client";
import {
  createFunction,
  createModelVersion,
  createRegisteredModel,
  createVolume,
  deleteFunction,
  deleteRegisteredModel,
  deleteVolume,
  getFunction,
  getRegisteredModel,
  getVolume,
  listFunctions,
  listModelVersions,
  listRegisteredModels,
  listVolumes,
  setModelAlias,
  deleteModelAlias,
} from "@/lib/api/endpoints/uc-objects";
import type { CreateFunction, CreateRegisteredModel, CreateVolume } from "@/lib/api/types";
import type { ObjectKind } from "../paths";

// Query keys and hooks of volumes, functions and registered models. Lists sit
// under the schema's key so a schema refresh reaches them.
export const objectKeys = {
  list: (kind: ObjectKind, catalog: string, schema: string) => ["catalog", catalog, "schema", schema, kind] as const,
  detail: (kind: ObjectKind, name: string) => [kind, name, "detail"] as const,
  versions: (name: string) => ["model", name, "versions"] as const,
};

const listFns = { volume: listVolumes, function: listFunctions, model: listRegisteredModels } as const;

export function useVolumes(catalog: string, schema: string) {
  return useQuery({ queryKey: objectKeys.list("volume", catalog, schema), queryFn: () => listFns.volume(catalog, schema) });
}

export function useFunctions(catalog: string, schema: string) {
  return useQuery({ queryKey: objectKeys.list("function", catalog, schema), queryFn: () => listFns.function(catalog, schema) });
}

export function useModels(catalog: string, schema: string) {
  return useQuery({ queryKey: objectKeys.list("model", catalog, schema), queryFn: () => listFns.model(catalog, schema) });
}

export function useVolume(name: string) {
  return useQuery({ queryKey: objectKeys.detail("volume", name), queryFn: () => getVolume(name) });
}

export function useFunction(name: string) {
  return useQuery({ queryKey: objectKeys.detail("function", name), queryFn: () => getFunction(name) });
}

export function useModel(name: string) {
  return useQuery({ queryKey: objectKeys.detail("model", name), queryFn: () => getRegisteredModel(name) });
}

export function useModelVersions(name: string) {
  return useQuery({ queryKey: objectKeys.versions(name), queryFn: () => listModelVersions(name) });
}

export function useCreateVolume(catalog: string, schema: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: Omit<CreateVolume, "catalog_name" | "schema_name">) => createVolume({ ...body, catalog_name: catalog, schema_name: schema }),
    onSuccess: () => refreshAfterWrite(client, objectKeys.list("volume", catalog, schema)),
  });
}

export function useCreateFunction(catalog: string, schema: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: Omit<CreateFunction, "catalog_name" | "schema_name">) => createFunction({ ...body, catalog_name: catalog, schema_name: schema }),
    onSuccess: () => refreshAfterWrite(client, objectKeys.list("function", catalog, schema)),
  });
}

export function useCreateModel(catalog: string, schema: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: Omit<CreateRegisteredModel, "catalog_name" | "schema_name">) =>
      createRegisteredModel({ ...body, catalog_name: catalog, schema_name: schema }),
    onSuccess: () => refreshAfterWrite(client, objectKeys.list("model", catalog, schema)),
  });
}

const deleteFns = { volume: deleteVolume, function: deleteFunction, model: deleteRegisteredModel } as const;

export function useDeleteObject(kind: ObjectKind, catalog: string, schema: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (name: string) => deleteFns[kind](name),
    onSuccess: (_data, name) => {
      client.removeQueries({ queryKey: objectKeys.detail(kind, name) });
      return refreshAfterWrite(client, objectKeys.list(kind, catalog, schema));
    },
  });
}

export function useCreateModelVersion(name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { source: string; comment?: string }) => createModelVersion(name, body),
    onSuccess: () => refreshAfterWrite(client, objectKeys.versions(name)),
  });
}

/** Sets or moves an alias; the model (which carries aliases) is refetched. */
export function useSetModelAlias(name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ alias, version }: { alias: string; version: number }) => setModelAlias(name, alias, version),
    onSuccess: () => refreshAfterWrite(client, objectKeys.detail("model", name)),
  });
}

/** Removes an alias (MANAGE); the model (which carries aliases) is refetched. */
export function useDeleteModelAlias(name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (alias: string) => deleteModelAlias(name, alias),
    onSuccess: () => refreshAfterWrite(client, objectKeys.detail("model", name)),
  });
}
