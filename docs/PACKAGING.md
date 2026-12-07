# CLI package manager rollout

HackAI CLI `v0.4.3` is published with checksum-verified binaries for macOS, Linux, and Windows. Homebrew and Scoop packages are live. The WinGet manifest has been submitted and is awaiting Microsoft’s review; its command becomes available after acceptance.

## Priority order

| Priority | Platform | Channel | User command | Publication work |
|---|---|---|---|---|
| Live | macOS | Homebrew tap | `brew trust --formula crabby605/hackai/hackai && brew install crabby605/hackai/hackai` | Formula pins both Apple Silicon and Intel downloads to their official v0.4.3 SHA-256 checksums. |
| Live | Windows | Scoop | `scoop bucket add hackai https://github.com/crabby605/scoop-hackai` then `scoop install hackai` | Manifest pins the official Windows x64 v0.4.3 ZIP checksum. |
| In review | Windows | WinGet | `winget install --id crabby605.hackai` after acceptance | [Microsoft community submission](https://github.com/microsoft/winget-pkgs/pull/499168) uses the official ZIP and checksum. |
| Available | macOS/Linux | Current installer | `curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash` | Verifies the checksum and installs to the user PATH. |
| Available | Windows | Current installer | `irm https://github.com/crabby605/hackai/releases/latest/download/install.ps1 | iex` | Verifies the checksum and adds the binary to the user PATH. |
| Next | Linux | AUR / Nix | Manager-specific | Add once there is a maintainer and an automated manifest-update path. Avoid distro repositories until signed `.deb`/`.rpm` artifacts and a maintained package-signing key exist. |

## Release checklist

1. Confirm `Cargo.toml`, `Cargo.lock`, and the release tag all report the same version.
2. Publish the four supported archives and checksum sidecars from the tag: macOS Apple Silicon, macOS Intel, Linux x86_64, Linux aarch64, plus the Windows x64 ZIP and executable.
3. Verify the SHA-256 sidecar against each archive before copying a digest into a package manifest.
4. Update the Homebrew formula and Scoop bucket. Submit a version manifest to Microsoft's community repository and wait for its review before advertising WinGet as live. Keep installer URLs on the official GitHub release.
5. Verify a clean install, PATH visibility, `hackai --version`, and upgrade behavior on each OS before advertising the package-manager command.
6. On each release, update the Homebrew formula and Scoop manifest; submit exactly one version's manifest set to WinGet. The release workflow can automate PR creation later, after separate tap/bucket repositories and scoped GitHub credentials are configured.

## Constraints

- Homebrew names packages as `tap/formula`, so its install reference remains `crabby605/hackai/hackai`; the dotted `crabby605.hackai` ID is for WinGet. The tap is maintained in `crabby605/homebrew-hackai`. New Homebrew versions require the formula-specific trust step shown above on Homebrew versions that enforce tap trust.
- WinGet requires an official downloadable asset, a stable package identifier, matching version and SHA-256, and acceptance of the manifest PR.
- Scoop needs its own bucket repository. Keep the manifest's hash pinned to the published release asset.
- Never guess or reuse a digest from another build.
