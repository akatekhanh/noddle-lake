import { redirect } from "next/navigation";

type Props = { params: Promise<{ workspace: string }> };

export default async function Page({ params }: Props) {
  const { workspace } = await params;
  redirect(`/w/${workspace}/catalog`);
}
