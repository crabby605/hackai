import { createHash } from "node:crypto"
import { readdir, readFile, stat, writeFile } from "node:fs/promises"
import { basename, join, resolve } from "node:path"

const root = resolve(process.cwd())
const dist = resolve(root, "dist")
const tag = process.env.RELEASE_TAG
const commit = process.env.RELEASE_COMMIT
const repository = process.env.GITHUB_REPOSITORY
if (!/^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(tag ?? "")) throw new Error("invalid release tag")
if (!/^[0-9a-f]{40}$/.test(commit ?? "")) throw new Error("invalid release commit")
if (repository !== "crabby605/hackai") throw new Error("unexpected release repository")

const paths = []
for (const name of await readdir(dist)) {
  if (name.startsWith("hackai-") || name === "trusted-cli-releases.sql" || name === "install-cli.sh" || name === "install.ps1") {
    const path = join(dist, name)
    if ((await stat(path)).isFile()) paths.push(path)
  } else if (name === "archives") {
    for (const archive of await readdir(join(dist, name))) {
      const path = join(dist, name, archive)
      if ((await stat(path)).isFile()) paths.push(path)
    }
  }
}

const artifacts = await Promise.all(paths.map(async (path) => {
  const bytes = await readFile(path)
  return { name: basename(path), sha256: createHash("sha256").update(bytes).digest("hex"), size: bytes.byteLength }
}))
artifacts.sort((left, right) => left.name < right.name ? -1 : left.name > right.name ? 1 : 0)
if (artifacts.length < 10 || new Set(artifacts.map((artifact) => artifact.name)).size !== artifacts.length) {
  throw new Error("release artifact set is incomplete or has duplicate names")
}
const manifest = { schema_version: 1, repository, tag, commit, artifacts }
await writeFile(join(dist, "hackai-release-manifest.json"), `${JSON.stringify(manifest)}\n`, { flag: "wx" })
console.log(`Prepared signed release manifest for ${artifacts.length} assets.`)
