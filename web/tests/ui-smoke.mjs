// Run against `bun run dev:demo` on localhost:3001. Install Chromium once
// with `bunx playwright install chromium`; CHROMIUM_PATH can select a system browser.
import assert from "node:assert/strict"
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright")
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM_PATH || undefined,
  headless: true,
})
const base = process.env.UI_BASE_URL || "http://127.0.0.1:3001"
try {
  for (const width of [375, 768, 1440]) {
    const errors = []
    let localAuthenticatedPreview = false
    for (const path of ["/", "/login", "/downloads", "/dashboard", "/projects", "/sessions", "/struggles", "/help", "/disputes"]) {
      const page = await browser.newPage({ viewport: { width, height: 900 } })
      page.on("pageerror", error => {
        // React's development profiler can emit this instrumentation error on
        // macOS Chrome when a streamed route closes mid-measure. It does not
        // indicate a page exception; continue to fail on application errors.
        if (!/^Failed to execute 'measure' on 'Performance': .* cannot have a negative time stamp\.$/.test(error.message)) {
          errors.push(error.message)
        }
      })
      const response = await page.goto(`${base}${path}`)
      assert.equal(response?.status(), 200, `${path} did not load`)
      const expectedPath = path === "/sessions" ? "/struggles" : path
      const actualPath = new URL(page.url()).pathname
      if (path === "/login" && actualPath === "/dashboard") {
        // A local preview with a configured development API token is already
        // authenticated server-side and intentionally skips OAuth.
        localAuthenticatedPreview = true
        await page.getByRole("heading", { name: "Activity" }).waitFor()
      } else {
        assert.equal(actualPath, expectedPath, `${path} redirected to an unexpected page`)
      }
      await page.locator("body").waitFor()
      await page.evaluate(() => document.fonts.ready)
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false, `${path} overflows at ${width}px`)
      if (["/", "/downloads"].includes(path) || (path === "/login" && actualPath === "/login")) {
        assert.equal(await page.locator('[data-slot="sidebar-wrapper"]').count(), 0, `${path} has workspace chrome`)
      }
      if (path === "/login" && actualPath === "/login") {
        const colors = await page.locator('[data-slot="button"]').first().evaluate(el => {
          const style = getComputedStyle(el)
          return [style.color, style.backgroundColor]
        })
        assert.notEqual(colors[0], colors[1], "Sign-in text disappears into button background")
      }
      if (path === "/dashboard") {
        if (width < 768) {
          await page.getByRole("button", { name: "Toggle Sidebar" }).click()
          await page.getByRole("dialog").waitFor()
        }
        await page.getByRole("link", { name: "Projects", exact: true }).first().click()
        await page.waitForURL("**/projects")
        if (width < 768) {
          await page.getByRole("dialog").waitFor({ state: "hidden" })
          await page.getByRole("button", { name: "Toggle Sidebar" }).click()
        }
        assert.equal(await page.getByRole("link", { name: "Projects", exact: true }).first().getAttribute("aria-current"), "page")
        if (width < 768) {
          await page.getByRole("button", { name: "Close", exact: true }).click()
          await page.getByRole("dialog").waitFor({ state: "hidden" })
        }
      }
      await page.close()
    }
    const settingsPage = await browser.newPage({ viewport: { width, height: 900 } })
    await settingsPage.goto(`${base}/settings`)
    if (localAuthenticatedPreview) {
      await settingsPage.getByRole("heading", { level: 1 }).waitFor()
    } else {
      await settingsPage.waitForURL("**/login")
    }
    await settingsPage.close()
    assert.deepEqual(errors, [], `Browser errors at ${width}px`)
    console.log(`PASS: pages, overflow, buttons, navigation at ${width}px`)
  }
} finally {
  await browser.close()
}
