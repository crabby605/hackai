"use client"

import { useEffect, useSyncExternalStore } from "react"

const subscribeToSessionStorage = () => () => {}

function hasRetried(key: string) {
  try { return window.sessionStorage.getItem(key) === "1" } catch { return false }
}

export default function ExpiredRedirect({ continueUrl }: { continueUrl: string }) {
  const key = `auth_retry_${continueUrl}`
  const retried = useSyncExternalStore(subscribeToSessionStorage, () => hasRetried(key), () => false)

  useEffect(() => {
    if (!hasRetried(key)) {
      try { window.sessionStorage.setItem(key, "1") } catch { return }
      const timer = window.setTimeout(() => {
        window.location.assign(new URL(`/auth/login?continue=${continueUrl}`, window.location.origin).toString())
      }, 900)
      return () => window.clearTimeout(timer)
    }
  }, [continueUrl, key])

  return (
    <p role="status" className="login-expired">
      {retried
        ? "Your session has expired. Please click Continue to sign in again."
        : "Your login expired, redirecting you to sign in…"}
    </p>
  )
}
