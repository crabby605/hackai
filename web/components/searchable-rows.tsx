"use client"

import { useState, type ReactNode } from "react"
import { Input } from "@/components/ui/input"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { TablePagination } from "@/components/table-pagination"

export function SearchableRows({ label, rows, headers }: {
  label?: string
  rows: { id: string; search: string; content: ReactNode }[]
  headers?: string[]
}) {
  const [query, setQuery] = useState("")
  const [page, setPage] = useState(0)
  const [size, setSize] = useState(10)
  const needle = query.trim().toLocaleLowerCase()
  const matches = rows.filter(row => row.search.toLocaleLowerCase().includes(needle))
  const visible = matches.slice(page * size, (page + 1) * size)
  return <>
    {label && <Input className="mb-3 max-w-sm" type="search" aria-label={label} placeholder={label}
      value={query} onChange={event => { setQuery(event.target.value); setPage(0) }} />}
    {headers ? <div className="review-table-wrap"><Table className="review-table">
      <TableHeader><TableRow>{headers.map(header => <TableHead key={header}>{header}</TableHead>)}</TableRow></TableHeader>
      <TableBody>{visible.length ? visible.map(row => <TableRow key={row.id}>{row.content}</TableRow>)
        : <TableRow><TableCell colSpan={headers.length} className="admin-empty">{needle ? "No results match your search." : "No records available."}</TableCell></TableRow>}</TableBody>
    </Table></div> : visible.length > 0 ? <div className="data-list">{visible.map(row => <div key={row.id}>{row.content}</div>)}</div>
      : <p className="text-sm text-muted-foreground">{needle ? "No results match your search." : "No records available."}</p>}
    <TablePagination page={page} size={size} total={matches.length} onPage={setPage}
      onSize={value => { setPage(0); setSize(value) }} />
  </>
}
