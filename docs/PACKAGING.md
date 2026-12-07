# CLI package manager rollout

HackAI currently has checksum-verified release installers for macOS, Linux, and Windows. Package-manager installs are not published yet. The CLI workspace is `0.4.3`, while the latest public GitHub release is `v0.4.1`; create the matching `v0.4.3` release before publishing package manifests so every manager points at the same binaries and version.

## Priority order

| Priority | Platform | Channel | User command | Publication work |
|---|---|---|---|---|
| 1 | macOS | Homebrew tap | `brew install crabby605/hackai/hackai` | Create `crabby605/homebrew-hackai`; add a formula with Apple Silicon and Intel archives and their release SHA-256 values. |
| 1 | Windows | WinGet | `winget install --id HackClub.HackAI` | Submit one versioned portable-package manifest to `microsoft/winget-pkgs`; point at the official x64 release executable and its checksum. |
| 1 | Windows | Scoop | `scoop bucket add hackai https://github.com/crabby605/scoop-hackai` then `scoop install hackai` | Create a public bucket repository and a manifest for the official x64 ZIP and checksum. |
| 2 | macOS/Linux | Current installer | `curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash` | Already published. Keep checksum verification and PATH setup intact. |
| 2 | Windows | Current installer | `irm https://github.com/crabby605/hackai/releases/latest/download/install.ps1 | iex` | Already published. Keep checksum verification and user-level PATH setup intact. |
| 3 | Linux | AUR / Nix | Manager-specific | Add after the stable release artifacts and update process are established. Avoid distro repositories until signed `.deb`/`.rpm` artifacts and a maintained package-signing key exist. |

## Release checklist

1. Confirm `Cargo.toml`, `Cargo.lock`, and the release tag all report the same version.
2. Publish the four supported archives and checksum sidecars from the tag: macOS Apple Silicon, macOS Intel, Linux x86_64, Linux aarch64, plus the Windows x64 ZIP and executable.
3. Verify the SHA-256 sidecar against each archive before copying a digest into a package manifest.
4. Publish the Homebrew formula and Scoop bucket, then submit the WinGet version manifest to Microsoft's community repository. Keep installer URLs on the official GitHub release.
5. Verify a clean install, PATH visibility, `hackai --version`, and upgrade behavior on each OS before advertising the package-manager command.
6. On each release, update the Homebrew formula and Scoop manifest; submit exactly one version's manifest set to WinGet. The release workflow can automate PR creation later, after separate tap/bucket repositories and scoped GitHub credentials are configured.

## Constraints

- A Homebrew tap is a separate GitHub repository named `homebrew-hackai`; a formula file in this source repository alone does not make `brew install crabby605/hackai/hackai` work.
- WinGet requires an official downloadable asset, a stable package identifier, matching version and SHA-256, and acceptance of the manifest PR.
- Scoop needs its own bucket repository. Keep the manifest's hash pinned to the published release asset.
- Do not publish v0.4.3 manifests until the v0.4.3 release assets exist. Never guess or reuse a digest from another build.
