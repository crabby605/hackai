import "@fontsource-variable/roboto-flex/standard.css"
import "./globals.css"
import "./theme.css"
import { cookies } from "next/headers"
import { getJson, isDemoModeEnabled } from "@/app/lib/api"
import { cn } from "@/lib/utils";
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar";
import { WorkspaceShell } from "@/components/workspace-shell";
import { WorkspaceNavLink } from "@/components/workspace-nav-link";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarSeparator,
} from "@/components/ui/sidebar";
import { Activity, LayoutDashboard, BarChart3, CircleDot, FolderGit2, CircleHelp, LogOut, Settings, ShieldCheck, MessageSquareText } from "lucide-react";
import type { LucideIcon } from "lucide-react";

interface Viewer { display_name: string | null; username: string; email: string | null; country_code: string | null; avatar_url: string | null; is_admin: boolean; is_ultra_admin?: boolean; is_program_reviewer?: boolean }

function flag(country: string | null | undefined) {
  return country && /^[A-Z]{2}$/.test(country) ? String.fromCodePoint(...[...country].map((letter) => 127397 + letter.charCodeAt(0))) : ""
}

const nav: Array<[string, string, LucideIcon]> = [
  ["Overview", "/dashboard", LayoutDashboard],
  ["Projects", "/projects", FolderGit2],
  ["Sessions", "/struggles", CircleDot],
  ["Disputes", "/disputes", MessageSquareText],
  ["Leaderboard", "/leaderboard", BarChart3],
  ["Program review", "/program-review", ShieldCheck],
]

export default async function RootLayout({ children }: { children: React.ReactNode }) {
  let viewer = await getJson<Viewer>("/api/v1/me")
  const cookieStore = await cookies()
  // Production HTTPS uses the __Host cookie; local HTTP uses this fallback.
  const cookie = cookieStore.get("__Host-hackai_session")?.value ?? cookieStore.get("hackai_session")?.value
  const demo = await isDemoModeEnabled()
  // `hackai dev` can authenticate server-side from ~/.hackai.cfg without a
  // browser cookie. Treat that verified local API identity like a session so
  // the workspace shell and navigation stay visible during real-data preview.
  const localApiPreview = process.env.NODE_ENV === "development" && Boolean(process.env.HACKAI_DEV_API_TOKEN)
  if (demo && !viewer) {
    viewer = { display_name: "Demo Admin", username: "demo-admin", email: null, country_code: null, avatar_url: null, is_admin: true, is_program_reviewer: false }
  }
  const name = viewer?.display_name ?? viewer?.username

  // Public marketing and auth pages should not inherit the workspace chrome.
  // The sidebar is only meaningful once a session exists.
  // A stale/invalid cookie must not expose workspace navigation on public or
  // auth pages. Only a verified API viewer gets the sidebar.
  if (!viewer || (!cookie && !demo && !localApiPreview)) {
    return (
      <html lang="en" className={cn("dark font-sans")}>
        <body className="public-shell">{children}</body>
      </html>
    )
  }

  return (
    <html lang="en" className={cn("dark font-sans")}>
      <body>
        <WorkspaceShell hasSession={Boolean(cookie && viewer)} sidebar={
          <Sidebar className="workspace-sidebar" collapsible="icon">
            <SidebarHeader>
              <SidebarMenu>
                <SidebarMenuItem>
                  <SidebarMenuButton render={<a href="/dashboard" />} size="lg" tooltip="HackAI workspace">
                    <span className="workspace-brand-mark"><Activity aria-hidden="true" /></span>
                    <span className="workspace-brand-copy"><b>HackAI</b><small>BUILD ACTIVITY</small></span>
                  </SidebarMenuButton>
                </SidebarMenuItem>
              </SidebarMenu>
            </SidebarHeader>
            <SidebarSeparator />
            <SidebarContent>
              <SidebarGroup>
                <SidebarGroupLabel>Workspace</SidebarGroupLabel>
                <SidebarGroupContent>
                  <SidebarMenu>
                    {nav.filter(([, href]) => href !== "/program-review" || viewer?.is_program_reviewer || viewer?.is_admin || viewer?.is_ultra_admin).map(([label, href, Icon]) => <SidebarMenuItem key={href}><WorkspaceNavLink href={href} label={label}><Icon /><span>{label}</span></WorkspaceNavLink></SidebarMenuItem>)}
                    {(viewer?.is_admin || viewer?.is_ultra_admin) && <SidebarMenuItem><WorkspaceNavLink href="/admin" label="Admin"><ShieldCheck /><span>Admin</span></WorkspaceNavLink></SidebarMenuItem>}
                  </SidebarMenu>
                </SidebarGroupContent>
              </SidebarGroup>
            </SidebarContent>
            <SidebarFooter>
              <SidebarMenu>
                {name && <SidebarMenuItem><WorkspaceNavLink href="/settings" label="Settings"><Settings /><span>Settings</span></WorkspaceNavLink></SidebarMenuItem>}
                <SidebarMenuItem><WorkspaceNavLink href="/help" label="Get help"><CircleHelp /><span>Get help</span></WorkspaceNavLink></SidebarMenuItem>
                <SidebarMenuItem>{name ? <form action="/logout" method="post"><SidebarMenuButton type="submit" tooltip="Sign out"><LogOut /><span>Sign out</span></SidebarMenuButton></form> : <SidebarMenuButton render={<a href="/login" />} tooltip={cookie ? "Reset sign-in" : "Sign in"}><LogOut /><span>{cookie ? "Reset sign-in" : "Sign in"}</span></SidebarMenuButton>}</SidebarMenuItem>
                {viewer && <SidebarMenuItem><SidebarMenuButton render={<a href={`/profile/${encodeURIComponent(viewer.username)}`} />} size="lg" tooltip={name ?? viewer.username}>
                  <Avatar className="profile-avatar" aria-hidden="true"><AvatarFallback>{(name ?? viewer.username).slice(0, 2).toUpperCase()}</AvatarFallback>{viewer.avatar_url && <AvatarImage src={viewer.avatar_url} alt="" referrerPolicy="no-referrer" />}</Avatar>
                  <span>{name} {flag(viewer.country_code)}</span>
                </SidebarMenuButton></SidebarMenuItem>}
              </SidebarMenu>
            </SidebarFooter>
          </Sidebar>
        }>{children}</WorkspaceShell>
      </body>
    </html>
  )
}
