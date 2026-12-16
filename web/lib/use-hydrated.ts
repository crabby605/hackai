import { useSyncExternalStore } from "react"

const subscribe = () => () => {}

/** False on the server and first client render, so local dates can't cause a hydration mismatch. */
export function useHydrated() {
  return useSyncExternalStore(subscribe, () => true, () => false)
}
