import { notFound } from "next/navigation"
import { getJson } from "@/app/lib/api"
import { ProgramManager } from "./manager"

type ProgramData = {
  programs: { id: number; slug: string; name: string; available?: boolean }[]
  projects: { id: number; name: string; owner_id: number; username: string; ysws_program_id: number | null; ysws_review_opt_in: boolean; reviewers: { id: number; username: string }[] }[]
  users: { id: number; username: string }[]
}

export default async function AdminProgramsPage() {
  const me = await getJson<{ is_admin: boolean; is_ultra_admin?: boolean }>("/api/v1/me")
  if (!me?.is_admin && !me?.is_ultra_admin) notFound()
  const initial = await getJson<ProgramData>("/api/v1/admin/ysws/programs")
  return <section className="dashboard mx-auto w-full max-w-[1440px] px-4">
    <p className="eyebrow">Admin tools</p>
    <h1 className="mb-2 text-3xl font-semibold">YSWS programs</h1>
    <p className="mb-6 max-w-3xl text-sm text-muted-foreground">Connect projects to a program and assign reviewers only to projects they need to review. A reviewer cannot access the rest of an account.</p>
    <ProgramManager initial={initial} />
  </section>
}
