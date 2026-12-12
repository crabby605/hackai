"use client"

import { usePathname } from "next/navigation"
import { SidebarInset, SidebarProvider, SidebarTrigger } from "@/components/ui/sidebar"
import { TooltipProvider } from "@/components/ui/tooltip"

const pageTitles: Array<[string, string]> = [
  ["/dashboard", "Overview"],
  ["/projects", "Projects"],
  ["/struggles", "Sessions"],
  ["/disputes", "Disputes"],
  ["/leaderboard", "Leaderboard"],
  ["/settings", "Settings"],
  ["/help", "Get help"],
  ["/admin", "Admin tools"],
  ["/profile", "Profile"],
]

export function WorkspaceShell({ children, sidebar, hasSession }: {
  children: React.ReactNode
  sidebar: React.ReactNode
  hasSession: boolean
}) {
  const pathname = usePathname()
  const pageTitle = pageTitles.find(([path]) => pathname === path || pathname.startsWith(`${path}/`))?.[1] ?? "Workspace"
  const publicPage = ["/login", "/landing", "/downloads", "/cli/pair", "/401", "/503", "/banned", "/unauthorized", "/unavailable"].includes(pathname)
    || (pathname === "/" && !hasSession)

  if (publicPage) return <div className="public-shell">{children}</div>

  return <TooltipProvider>
    <SidebarProvider>
      {sidebar}
      <SidebarInset className="min-w-0">
        <header className="workspace-topbar flex h-14 shrink-0 items-center gap-3 border-b px-4">
          <SidebarTrigger />
          <span className="workspace-topbar-title">{pageTitle}</span>
        </header>
        <div key={pathname} className="page workspace-page">{children}</div>
      </SidebarInset>
    </SidebarProvider>
  </TooltipProvider>
}
