# CLI package manager rollout

Status on 2026-12-16: HackAI CLI `v0.4.11` is published with checksum-verified binaries for macOS, Linux, and Windows, and with Debian `.deb` and Fedora/RHEL `.rpm` packages for x86_64 and ARM64. Homebrew and Scoop packages are live but still install `v0.4.3`. The WinGet manifest, also for `v0.4.3`, is awaiting Microsoft’s review; its command becomes available after acceptance. The Arch `hackai-bin` AUR recipe is prepared for `v0.4.3` but not published.

## Priority order

| Priority | Platform | Channel | User command | Publication work |
|---|---|---|---|---|
| Live | macOS | Homebrew tap | `brew install crabby605/hackai/hackai` | Formula pins both Apple Silicon and Intel downloads to their official v0.4.3 SHA-256 checksums. Needs updating to the current release. |
| Live | Windows | Scoop | `scoop bucket add hackai https://github.com/crabby605/scoop-hackai` then `scoop install hackai` | Manifest pins the official Windows x64 v0.4.3 executable checksum. Needs updating to the current release. |
| In review | Windows | WinGet | `winget install --id crabby605.hackai` after acceptance | [Microsoft community submission](https://github.com/microsoft/winget-pkgs/pull/499168) uses the official ZIP and checksum. |
| Available | macOS/Linux | Current installer | `curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash` | Verifies the checksum and installs to the user PATH. |
| Available | Debian/Ubuntu, Fedora/RHEL | Native package via installer | `curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash -s -- --system-package` | Installs the matching `.deb` or `.rpm` system-wide after checksum verification; uses `sudo` if needed. |
| Available | Windows | Current installer | `irm https://github.com/crabby605/hackai/releases/latest/download/install.ps1 | iex` | Verifies the checksum and adds the binary to the user PATH. |
| Available | Debian/Ubuntu | Release `.deb` | `sudo apt install ./hackai-linux-amd64.deb` | Download the matching `amd64` or `arm64` asset first. Installs a system binary; updates use the next release package. |
| Available | Fedora/RHEL | Release `.rpm` | `sudo dnf install ./hackai-linux-x86_64.rpm` | Download the matching `x86_64` or `aarch64` asset first. Installs a system binary; updates use the next release package. |
| Recipe prepared | Arch Linux | AUR `hackai-bin` | `yay -S hackai-bin` after publication | Pinned to official release binaries and checksums; publication requires the maintainer's AUR account. |
| Planned | Nix | Nix package | — | No maintained derivation yet. |

## Release checklist

1. Confirm `Cargo.toml`, `Cargo.lock`, and the release tag all report the same version.
2. Publish supported archives and checksum sidecars from the tag: macOS Apple Silicon and Intel, Linux x86_64 and aarch64 binaries/archives plus `.deb` and `.rpm` packages, and the Windows x64 ZIP and executable.
3. Verify the SHA-256 sidecar against each archive before copying a digest into a package manifest.
4. Update the Homebrew formula and Scoop bucket. Submit a version manifest to Microsoft's community repository and wait for its review before advertising WinGet as live. Keep installer URLs on the official GitHub release.
5. Verify a clean install, PATH visibility, `hackai --version`, and upgrade behavior on each OS before advertising the package-manager command.
6. On each release, update the Homebrew formula and Scoop manifest; submit exactly one version's manifest set to WinGet. The release workflow can automate PR creation later, after separate tap/bucket repositories and scoped GitHub credentials are configured.

## Constraints

- Homebrew names packages as `tap/formula`, so its install reference remains `crabby605/hackai/hackai`; the dotted `crabby605.hackai` ID is for WinGet. The tap is maintained in `crabby605/homebrew-hackai`. On Homebrew versions that enforce tap trust, installing by the fully qualified formula name trusts only that formula.
- WinGet requires an official downloadable asset, a stable package identifier, matching version and SHA-256, and acceptance of the manifest PR.
- Scoop needs its own bucket repository. Keep the manifest's hash pinned to the published release asset.
- `.deb` and `.rpm` are direct release downloads, not apt/dnf repositories. `apt install hackai` and `dnf install hackai` require repository metadata and signing keys; until that is hosted, use the local package path (`./hackai…deb` or `./hackai…rpm`). Users download a later package to upgrade.
- The shell installer keeps its user-local binary behavior by default. `--system-package` explicitly selects the distro's `.deb` or `.rpm` asset, verifies its SHA-256 sidecar, and calls `apt-get`, `dnf`, or `yum` with elevation only for that package installation.
- The Arch `PKGBUILD` pins binary and license checksums. Bump `pkgver`, both release URLs, binary checksums, and `.SRCINFO` on every CLI release before publishing to AUR.
- Never guess or reuse a digest from another build.

## Publish the Arch package

The `packaging/arch/hackai-bin/PKGBUILD` recipe is prepared, but it is not in the AUR until its maintainer publishes it. To publish it:

1. Create an AUR account and add your SSH public key in the account settings.
2. From an Arch Linux environment with `base-devel` and `git` installed, clone the package repository:

   ```sh
   git clone ssh://aur@aur.archlinux.org/hackai-bin.git
   cd hackai-bin
   ```

3. Copy the prepared `PKGBUILD` into this directory. Regenerate the metadata and test the recipe against the release assets:

   ```sh
   makepkg --printsrcinfo > .SRCINFO
   makepkg --verifysource
   makepkg -sf
   ```

4. Commit and publish both files:

   ```sh
   git add PKGBUILD .SRCINFO
   git commit -m "Initial import"
   git push
   ```

After AUR accepts the first push, users can install with `yay -S hackai-bin` or `paru -S hackai-bin`. For later releases, update `pkgver`, checksums, and `.SRCINFO`, build and verify the package again, then push the update. See the [AUR submission guide](https://wiki.archlinux.org/title/AUR_submission_guidelines) and [package guidelines](https://wiki.archlinux.org/title/Arch_package_guidelines).
