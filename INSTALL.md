# Install HackAI

Pick your operating system, paste the command into your terminal, and press Enter. You can also get the command for your device on the [Downloads page](https://hackai.crabby605.hackclub.app/downloads).

## macOS or Linux

Open Terminal and run:

```bash
curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash
```

Then run `hackai --version`. If your shell says `command not found`, follow the installer's PATH instructions or run `~/.local/bin/hackai --version` to check the binary directly.

On macOS with Homebrew, install with the `hackai` formula from the `crabby605/hackai` tap:

```sh
brew install crabby605/hackai/hackai
```

### Debian/Ubuntu or Fedora/RHEL

The installer can use the release's native `.deb` or `.rpm` package. This mode installs system-wide and asks for `sudo` when needed; the default installer remains a user-local binary install.

```bash
curl -fsSL https://github.com/crabby605/hackai/releases/latest/download/install-cli.sh | bash -s -- --system-package
```

Debian/Ubuntu uses `apt-get`; Fedora/RHEL uses `dnf` (or `yum`). The installer verifies the package's SHA-256 sidecar before invoking the package manager.

### Debian or Ubuntu

Download the package for your CPU from the [latest release](https://github.com/crabby605/hackai/releases/latest): `hackai-linux-amd64.deb` for Intel/AMD, or `hackai-linux-arm64.deb` for ARM64. In the download folder, run:

```bash
sudo apt install ./hackai-linux-amd64.deb
```

Use `hackai-linux-arm64.deb` in the command on an ARM64 device. To upgrade, download the newer release package and run the same command again.

### Fedora

Download `hackai-linux-x86_64.rpm` for Intel/AMD or `hackai-linux-aarch64.rpm` for ARM64 from the [latest release](https://github.com/crabby605/hackai/releases/latest). In the download folder, run:

```bash
sudo dnf install ./hackai-linux-x86_64.rpm
```

Use `hackai-linux-aarch64.rpm` on an ARM64 device. To upgrade, download the newer release package and run the same command again.

### Arch Linux

The `hackai-bin` AUR recipe is prepared for x86_64 and ARM64. Once it is published, install with an AUR helper such as `yay`:

```bash
yay -S hackai-bin
```

Until then, use the macOS/Linux installer above; it works on Arch too.

## Windows x64

Open PowerShell and run:

```powershell
irm https://github.com/crabby605/hackai/releases/latest/download/install.ps1 | iex
```

Open a new PowerShell window and run `hackai --version`. The installer adds HackAI to your user PATH.

With Scoop, install with:

```powershell
scoop bucket add hackai https://github.com/crabby605/scoop-hackai
scoop install hackai
```

Homebrew and Scoop can be behind the latest release; compare `hackai --version` with the [releases page](https://github.com/crabby605/hackai/releases/latest). Use the installer above if you need the newest version.

WinGet support is under Microsoft review. Once it is accepted, install with `winget install --id crabby605.hackai`.

## Install by downloading a file

If you'd rather download the CLI yourself, open the [latest release](https://github.com/crabby605/hackai/releases/latest) and choose the archive under **Assets**.

| Your computer | Download |
|---|---|
| Mac with an Apple chip | `hackai-macos-aarch64.tar.gz` |
| Mac with an Intel chip | `hackai-macos-x86_64.tar.gz` |
| Linux on Intel or AMD | `hackai-linux-x86_64.tar.gz` |
| Linux on ARM64 | `hackai-linux-aarch64.tar.gz` |
| Windows x64 | `hackai-windows-x86_64.zip` |

On a Mac, **Apple menu → About This Mac** shows which chip or processor you have. Extract the archive, then open a terminal in the extracted folder. Run `./hackai --version` on macOS or Linux, or `.\hackai.exe --version` on Windows. To use `hackai` from any folder, use the installer above or move the binary into a directory on your PATH.

## Connect your first project

1. Open a terminal in the folder you want to track. It does not need to be a Git repository.
2. Run `hackai track` and answer the setup prompts. If you choose dashboard sync and haven't connected an account, HackAI shows a sign-in link. Press Enter to open it. The first sync runs after authorization.
3. Open your [dashboard](https://hackai.crabby605.hackclub.app/dashboard). Run `hackai sync` whenever you want to sync again; a background sync worker is installed for opted-in projects.

If you prefer an API key, choose **API key** on the [Downloads page](https://hackai.crabby605.hackclub.app/downloads). Download `.hackai.cfg` into the project folder before running `hackai track`. Keep that file out of Git.

For tracking on your device only, skip sign-in and run `hackai track --local-only`. Open `hackai dash` to review it in the terminal.

## For coding agents

- If the request is to install HackAI, run only the installer for the current operating system and verify the result. Report the installed version and path.
- Download from the official GitHub release URLs above. The installers verify the binary checksum. Reuse an existing installation if it already meets the requested version.
- To install a specific release, replace `releases/latest/download` with `releases/download/<tag>` in the download URL. Also pass `--version <tag>` to the Unix installer (for the piped command, use `bash -s -- --version <tag>`) or `-Version <tag>` to the PowerShell script.
- When folder setup is requested, use `hackai track --local-only` for local setup or `hackai track --dashboard` when the user has chosen dashboard sync. The folder does not need to be a Git repository. Interactive dashboard tracking starts browser pairing when needed; let the user complete it. Keep API keys out of logs, chat, and Git.
- If dashboard setup was requested and credentials are available, run `hackai whoami` and `hackai sync` from the project. Report whether sync succeeded. If pairing or a setup prompt needs the user's input, tell them which step is waiting.

## Update

If you used the shell or PowerShell installer, run `hackai update`. Then run `hackai track` again in each project to refresh its hooks.

See the [CLI guide](docs/CLI.md) for commands and harness coverage.
