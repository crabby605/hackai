"use client"

import { useEffect, useState } from "react"
import { Card, CardContent, CardHeader } from "@/components/ui/card"

type Device = {
  id: number
  name: string
  created_at: string
  last_used_at: string | null
  upload_signing: boolean
}

function localDate(value: string | null) {
  if (!value) return "Not used yet"
  const date = new Date(value)
  return Number.isNaN(date.valueOf())
    ? "Unknown"
    : new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" }).format(date)
}

export default function DeviceSessions() {
  const [devices, setDevices] = useState<Device[]>([])
  const [message, setMessage] = useState("")

  useEffect(() => {
    let active = true
    void fetch("/api/v1/me/devices", { credentials: "include", cache: "no-store" })
      .then(async response => {
        if (!response.ok) throw new Error("Couldn’t load signed-in devices.")
        return await response.json() as { devices?: Device[] }
      })
      .then(body => { if (active) setDevices(body.devices ?? []) })
      .catch(error => {
        if (active) setMessage(error instanceof Error ? error.message : "Couldn’t load signed-in devices.")
      })
    return () => { active = false }
  }, [])

  return (
    <Card className="settings-card">
      <CardHeader className="settings-card-heading">
        <div>
          <h2>Signed-in devices</h2>
          <p>Each computer keeps its own login. HackAI never revokes API keys; use <code>hackai logout</code> on a computer to remove its local login.</p>
        </div>
      </CardHeader>
      <CardContent>
        {devices.length === 0 ? <p className="field-help">No signed-in devices yet.</p> : (
          <ul className="device-session-list">
            {devices.map(device => (
              <li key={device.id} className="device-session-row">
                <div>
                  <strong>{device.name}</strong>
                  <p>Last used {localDate(device.last_used_at)} · Added {localDate(device.created_at)}</p>
                  <small>{device.upload_signing ? "Signed uploads enabled" : "API access only"}</small>
                </div>
              </li>
            ))}
          </ul>
        )}
        <p className="field-help" role="status">{message}</p>
      </CardContent>
    </Card>
  )
}
