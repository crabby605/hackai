"use client"

import { useEffect, useRef, useState } from "react"
import { Progress } from "material/react"
import "material/styles/progress"
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"
import { TechnologyMark } from "@/components/technology-mark"

export function LandingSessionDemo() {
  const section = useRef<HTMLDivElement>(null)
  const [playing, setPlaying] = useState(false)

  useEffect(() => {
    const element = section.current
    if (!element || typeof IntersectionObserver === "undefined") return

    const observer = new IntersectionObserver(entries => {
      if (!entries.some(entry => entry.isIntersecting)) return
      setPlaying(true)
      observer.disconnect()
    }, { threshold: 0.6 })
    observer.observe(element)
    return () => observer.disconnect()
  }, [])

  return (
    <Card ref={section} role="region" className="poster-tracker" data-playing={playing} aria-label="Example Claude Code session">
      <CardHeader className="poster-tracker-header">
        <span className="poster-tracker-icon" aria-hidden="true">
          <TechnologyMark kind="harness" value="Claude Code" className="size-6" />
        </span>
        <div className="min-w-0">
          <CardTitle>Fix dark-mode contrast</CardTitle>
          <CardDescription>Claude Code · Simulated session</CardDescription>
        </div>
        <div className="poster-tracker-clock">
          <span className="sr-only">Example elapsed time, 28 seconds</span>
          <span aria-hidden="true">00:<span className="poster-tracker-seconds"><span>00</span><span>07</span><span>19</span><span>28</span></span></span>
        </div>
      </CardHeader>
      <CardContent>
      <ol className="poster-tracker-turns">
        <li><b>You</b><span>Spotted a hard-to-read button in dark mode.</span></li>
        <li><b>Claude</b><span>Changed the button colors and checked contrast.</span></li>
        <li><b>You</b><span>Checked the fix in the browser.</span></li>
      </ol>
      <div className="poster-demo-result">
        <div className="poster-demo-time" aria-hidden="true"><Progress shape="wavy" value={9 / 28 * 100} showStopIndicator={false} /></div>
        <dl>
          <div><dt>Your activity</dt><dd>9s</dd></div>
          <div><dt>Agent runtime</dt><dd>19s</dd></div>
        </dl>
      </div>
      </CardContent>
    </Card>
  )
}
