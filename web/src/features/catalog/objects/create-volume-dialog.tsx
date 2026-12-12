"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, Textarea, useToast } from "@/components/kit";
import type { VolumeType } from "@/lib/api/types";
import { useObjectHref } from "../use-catalog-href";
import { NAME_PATTERN } from "./format";
import { useCreateVolume } from "./queries";

type Props = { catalog: string; schema: string; open: boolean; onOpenChange: (open: boolean) => void };

const TYPES = [
  { value: "MANAGED", label: "Managed - files under the schema's storage" },
  { value: "EXTERNAL", label: "External - files in an external location" },
];

/** Needs CREATE VOLUME on the schema; an external volume also needs CREATE EXTERNAL VOLUME on the location. */
export function CreateVolumeDialog({ catalog, schema, open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [type, setType] = useState<VolumeType>("MANAGED");
  const [location, setLocation] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateVolume(catalog, schema);
  const router = useRouter();
  const objectHref = useObjectHref();
  const { toast } = useToast();
  const nameError = touched && !NAME_PATTERN.test(name.trim()) ? "Enter a name: letters, digits and underscores." : null;
  const locationError = touched && type === "EXTERNAL" && !/^s3:\/\/.+/.test(location.trim()) ? "Enter an s3:// path inside an external location." : null;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setType("MANAGED");
      setLocation("");
      setComment("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!NAME_PATTERN.test(name.trim()) || (type === "EXTERNAL" && !/^s3:\/\/.+/.test(location.trim()))) return;
    create.mutate(
      {
        name: name.trim(),
        volume_type: type,
        storage_location: type === "EXTERNAL" ? location.trim() : undefined,
        comment: comment.trim() || undefined,
      },
      {
        onSuccess: (volume) => {
          toast({ title: `Volume ${volume.full_name ?? volume.name} created.` });
          close(false);
          router.push(objectHref(catalog, schema, volume.name ?? name.trim(), "volume"));
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create volume"
      description={`In schema ${catalog}.${schema}. You become its owner.`}
      dismissible={name === "" && location === "" && comment === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Create
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field id="volume-name" label="Name" error={nameError}>
          <Input id="volume-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        <Field id="volume-type" label="Type">
          <Select id="volume-type" aria-label="Type" value={type} onValueChange={(value) => setType(value as VolumeType)} options={TYPES} />
        </Field>
        {type === "EXTERNAL" ? (
          <Field
            id="volume-location"
            label="Storage location"
            hint="A path inside an external location you hold CREATE EXTERNAL VOLUME on."
            error={locationError}
          >
            <Input
              id="volume-location"
              placeholder="s3://bucket/prefix"
              value={location}
              onChange={(event) => setLocation(event.target.value)}
              aria-invalid={locationError ? true : undefined}
            />
          </Field>
        ) : null}
        <Field id="volume-comment" label="Comment" hint="Optional.">
          <Textarea id="volume-comment" rows={2} value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
