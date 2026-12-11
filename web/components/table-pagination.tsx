"use client"

import { ChevronLeft, ChevronRight, ChevronsLeft, ChevronsRight } from "lucide-react"
import { Button } from "@/components/ui/button"

export function TablePagination({ page, size, total, hasNext, disabled, onPage, onSize }: {
  page: number
  size: number
  total?: number
  hasNext?: boolean
  disabled?: boolean
  onPage: (page: number) => void
  onSize: (size: number) => void
}) {
  const pages = total == null ? undefined : Math.max(1, Math.ceil(total / size))
  const canAdvance = pages == null ? hasNext : page < pages - 1
  return <nav aria-label="Pagination" className="flex flex-wrap items-center justify-end gap-3 py-4 text-sm">
    {total != null && <span className="mr-auto text-muted-foreground">{total} results</span>}
    <label className="flex items-center gap-2">Rows per page
      <select className="rounded-lg border bg-background px-2 py-1.5" value={size} onChange={event => onSize(Number(event.target.value))}>
        {[10, 20, 50].map(value => <option key={value}>{value}</option>)}
      </select>
    </label>
    <span aria-live="polite">Page {page + 1}{pages != null && ` of ${pages}`}</span>
    <div className="flex gap-1">
      <Button variant="outline" size="icon-sm" aria-label="First page" disabled={disabled || page === 0} onClick={() => onPage(0)}><ChevronsLeft /></Button>
      <Button variant="outline" size="icon-sm" aria-label="Previous page" disabled={disabled || page === 0} onClick={() => onPage(page - 1)}><ChevronLeft /></Button>
      <Button variant="outline" size="icon-sm" aria-label="Next page" disabled={disabled || !canAdvance} onClick={() => onPage(page + 1)}><ChevronRight /></Button>
      {pages != null && <Button variant="outline" size="icon-sm" aria-label="Last page" disabled={disabled || !canAdvance} onClick={() => onPage(pages - 1)}><ChevronsRight /></Button>}
    </div>
  </nav>
}
