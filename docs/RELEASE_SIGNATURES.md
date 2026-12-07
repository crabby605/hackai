# Verifying CLI release signatures

HackAI release assets include a detached ML-DSA-65 signature over a release manifest. The manifest lists each artifact's SHA-256 digest and byte length. Verification checks the signature and every listed asset; it does not install or execute binaries.

Download `hackai-release-manifest.json`, `hackai-release-signature.json`, `hackai-release-public-key.json`, and the release assets into one directory. From a trusted HackAI source checkout with Node.js 24.7 or newer, run:

```sh
node scripts/release-signing/verify-manifest.mjs \
  hackai-release-manifest.json \
  hackai-release-signature.json \
  hackai-release-public-key.json \
  .
```

The public key is also available at the signer's `/v1/public-key` endpoint. Before trusting a release, compare its key ID with a public key from a separately trusted HackAI source checkout. A public key shipped alongside a signature is not, by itself, a trusted identity.

This is a release-signing client guide. The Cloudflare Worker and its deployment instructions live in the separate `CF-SoftKMS` repository.
