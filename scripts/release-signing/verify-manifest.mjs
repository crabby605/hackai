import { createHash, webcrypto } from "node:crypto"
import { readFile } from "node:fs/promises"
import { join } from "node:path"

const [manifestPath, signaturePath, publicKeyPath, artifactDirectory] = process.argv.slice(2)
if (!manifestPath || !signaturePath || !publicKeyPath || !artifactDirectory) {
  console.error("Usage: node verify-manifest.mjs <manifest.json> <signature.json> <public-key.json> <artifact-directory>")
  process.exit(2)
}
const manifest = JSON.parse(await readFile(manifestPath, "utf8"))
const envelope = JSON.parse(await readFile(signaturePath, "utf8"))
const publicKey = JSON.parse(await readFile(publicKeyPath, "utf8"))
if (
  manifest.schema_version !== 1 || manifest.repository !== "crabby605/hackai" ||
  !/^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(manifest.tag ?? "") ||
  !/^[0-9a-f]{40}$/.test(manifest.commit ?? "") ||
  !Array.isArray(manifest.artifacts) || manifest.artifacts.length === 0 || manifest.artifacts.length > 100 ||
  envelope.algorithm !== "ML-DSA-65" || !/^[0-9a-f]{64}$/.test(envelope.manifest_sha256 ?? "") ||
  !/^[0-9a-f]{64}$/.test(envelope.key_id ?? "") ||
  !/^[A-Za-z0-9_-]+$/.test(envelope.signature_base64url ?? "") ||
  publicKey.kty !== "AKP" || publicKey.alg !== "ML-DSA-65" ||
  typeof publicKey.pub !== "string" || !Array.isArray(publicKey.key_ops) || !publicKey.key_ops.includes("verify")
) throw new Error("unsupported or malformed release signature data")

const artifacts = [...manifest.artifacts].sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
const names = new Set()
for (const artifact of artifacts) {
  if (
    !artifact || typeof artifact.name !== "string" || !/^[A-Za-z0-9][A-Za-z0-9._+-]{0,127}$/.test(artifact.name) ||
    names.has(artifact.name) || !/^[0-9a-f]{64}$/.test(artifact.sha256 ?? "") ||
    !Number.isSafeInteger(artifact.size) || artifact.size < 0
  ) throw new Error("malformed or duplicate artifact in manifest")
  names.add(artifact.name)
}
const canonical = JSON.stringify({
  schema_version: 1,
  repository: manifest.repository,
  tag: manifest.tag,
  commit: manifest.commit,
  artifacts: artifacts.map(({ name, sha256, size }) => ({ name, sha256, size })),
})
const bytes = new TextEncoder().encode(canonical)
const digest = createHash("sha256").update(bytes).digest("hex")
const keyBytes = Buffer.from(publicKey.pub.replaceAll("-", "+").replaceAll("_", "/"), "base64")
if (keyBytes.byteLength !== 1952) throw new Error("unexpected ML-DSA-65 public key size")
const keyId = createHash("sha256").update(keyBytes).digest("hex")
if (envelope.manifest_sha256 !== digest || envelope.key_id !== keyId) throw new Error("manifest digest or signing key ID mismatch")
const key = await webcrypto.subtle.importKey("jwk", publicKey, { name: "ML-DSA-65" }, false, ["verify"])
const signature = Buffer.from(envelope.signature_base64url.replaceAll("-", "+").replaceAll("_", "/"), "base64")
if (signature.byteLength !== 3309) throw new Error("unexpected ML-DSA-65 signature size")
if (!await webcrypto.subtle.verify({ name: "ML-DSA-65" }, key, signature, bytes)) throw new Error("release signature is invalid")
for (const artifact of artifacts) {
  const artifactBytes = await readFile(join(artifactDirectory, artifact.name))
  const artifactHash = createHash("sha256").update(artifactBytes).digest("hex")
  if (artifactBytes.byteLength !== artifact.size || artifactHash !== artifact.sha256) {
    throw new Error(`artifact verification failed: ${artifact.name}`)
  }
}
console.log(`Valid ML-DSA-65 signature for ${manifest.tag} (${artifacts.length} assets).`)
