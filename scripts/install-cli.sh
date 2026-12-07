#!/usr/bin/env bash
# HackAI CLI Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | bash
#        curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | bash -s -- --version v0.1.0

set -euo pipefail

# Configuration
REPO="crabby605/hackai"
BINARY_NAME="hackai"
BINARY_FILE_NAME="hackai"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"
GITHUB_API="https://api.github.com/repos/${REPO}"

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

# Helper functions
log_info() { echo -e "${BLUE}[info]${NC} $*" >&2; }
log_success() { echo -e "${GREEN}[success]${NC} $*" >&2; }
log_warn() { echo -e "${YELLOW}[warn]${NC} $*" >&2; }
log_error() { echo -e "${RED}[error]${NC} $*" >&2; }

usage() {
    cat <<EOF
HackAI CLI Installer

Usage: $0 [options]

Options:
    --version VERSION    Install specific version (default: latest)
    --dir DIR           Installation directory (default: ~/.local/bin)
    --force             Overwrite existing installation
    --system-package    On Debian/Ubuntu or Fedora/RHEL, install the native .deb/.rpm
                        package with apt or dnf instead of a user-local binary
    --login             Start Hack Club device authorization after installation
    --dry-run           Show what would be done without executing
    --help              Show this help

Environment variables:
    INSTALL_DIR         Installation directory (default: ~/.local/bin)
    HACKAI_SERVER_URL   Server URL for the CLI (default: https://hackai.crabby605.hackclub.app)

Examples:
    # Install latest release
    curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | bash

    # Install specific version
    curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | bash -s -- --version v0.1.0

    # Custom install directory
    curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | INSTALL_DIR=/usr/local/bin bash

    # Install and authenticate the current repository
    curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | bash -s -- --login

    # Install the native system package on Debian/Ubuntu or Fedora/RHEL
    curl -fsSL https://raw.githubusercontent.com/crabby605/hackai/main/scripts/install-cli.sh | bash -s -- --system-package

EOF
}

# Parse arguments
VERSION=""
FORCE=false
DRY_RUN=false
LOGIN=false
SYSTEM_PACKAGE=false
SYSTEM_PACKAGE_TMP_DIR=""

cleanup_system_package_temp() {
    if [[ -n "$SYSTEM_PACKAGE_TMP_DIR" ]]; then
        rm -rf -- "$SYSTEM_PACKAGE_TMP_DIR"
    fi
}
trap cleanup_system_package_temp EXIT

while [[ $# -gt 0 ]]; do
    case $1 in
        --version)
            VERSION="$2"
            shift 2
            ;;
        --dir)
            INSTALL_DIR="$2"
            shift 2
            ;;
        --force)
            FORCE=true
            shift
            ;;
        --login)
            LOGIN=true
            shift
            ;;
        --system-package)
            SYSTEM_PACKAGE=true
            shift
            ;;
        --dry-run)
            DRY_RUN=true
            shift
            ;;
        --help)
            usage
            exit 0
            ;;
        *)
            log_error "Unknown option: $1"
            usage
            exit 1
            ;;
    esac
done

# Detect platform
detect_platform() {
    local os arch
    case "$(uname -s)" in
        Linux*)     os="linux" ;;
        Darwin*)    os="macos" ;;
        CYGWIN*|MINGW*|MSYS*) os="windows" ;;
        *)          log_error "Unsupported OS: $(uname -s)"; exit 1 ;;
    esac

    case "$(uname -m)" in
        x86_64|amd64)   arch="x86_64" ;;
        arm64|aarch64)  arch="aarch64" ;;
        *)              log_error "Unsupported architecture: $(uname -m)"; exit 1 ;;
    esac

    [[ "$os" == "windows" ]] && BINARY_FILE_NAME="${BINARY_NAME}.exe"
    echo "${os}-${arch}"
}

# Install a checksum-verified native Linux package. The default remains a
# user-local binary install; system package installation is always explicit.
download_file() {
    local url="$1" destination="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 2 --connect-timeout 10 -o "$destination" "$url"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --tries=3 -O "$destination" "$url"
    else
        log_error "curl or wget required"
        return 1
    fi
}

detect_system_package_manager() {
    local distro="" id_like="" key value
    if [[ -r /etc/os-release ]]; then
        while IFS='=' read -r key value; do
            value="${value%\"}"; value="${value#\"}"
            case "$key" in
                ID) distro="$value" ;;
                ID_LIKE) id_like="$value" ;;
            esac
        done < /etc/os-release
    fi
    case " $distro $id_like " in
        *" debian "*|*" ubuntu "*|*" linuxmint "*|*" pop "*)
            command -v apt-get >/dev/null 2>&1 || return 1
            echo apt
            ;;
        *" fedora "*|*" rhel "*|*" centos "*|*" rocky "*|*" alma "*)
            if command -v dnf >/dev/null 2>&1; then echo dnf
            elif command -v yum >/dev/null 2>&1; then echo yum
            else return 1
            fi
            ;;
        *) return 1 ;;
    esac
}

install_system_package() {
    local version="$1" platform="$2" manager asset tmp_dir expected actual sudo_cmd=()
    if [[ "$platform" != linux-* ]]; then
        log_error "--system-package is only available on Linux"
        return 1
    fi
    manager=$(detect_system_package_manager) || {
        log_error "Could not identify a supported Debian/Ubuntu or Fedora/RHEL package manager"
        return 1
    }
    case "$manager:$platform" in
        apt:linux-x86_64) asset="hackai-linux-amd64.deb" ;;
        apt:linux-aarch64) asset="hackai-linux-arm64.deb" ;;
        dnf:linux-x86_64|yum:linux-x86_64) asset="hackai-linux-x86_64.rpm" ;;
        dnf:linux-aarch64|yum:linux-aarch64) asset="hackai-linux-aarch64.rpm" ;;
        *) log_error "No native package is available for $manager on $platform"; return 1 ;;
    esac

    SYSTEM_PACKAGE_TMP_DIR=$(mktemp -d)
    tmp_dir="$SYSTEM_PACKAGE_TMP_DIR"
    local url="https://github.com/${REPO}/releases/download/${version}/${asset}"
    log_info "Downloading ${asset}"
    download_file "$url" "$tmp_dir/$asset"
    download_file "$url.sha256" "$tmp_dir/$asset.sha256"
    expected=$(awk '{print $1}' "$tmp_dir/$asset.sha256" | tr '[:upper:]' '[:lower:]')
    if [[ ! "$expected" =~ ^[a-f0-9]{64}$ ]]; then
        log_error "Release checksum is missing or malformed"
        return 1
    fi
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$tmp_dir/$asset" | awk '{print $1}')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$tmp_dir/$asset" | awk '{print $1}')
    else
        log_error "No SHA-256 tool found, refusing to install"
        return 1
    fi
    if [[ "$expected" != "$actual" ]]; then
        log_error "Checksum mismatch for $asset"
        return 1
    fi
    log_success "Checksum verified"

    if [[ "$EUID" -ne 0 ]]; then
        command -v sudo >/dev/null 2>&1 || {
            log_error "Install sudo or rerun this command as root to use $manager"
            return 1
        }
        sudo_cmd=(sudo)
    fi
    case "$manager" in
        apt) "${sudo_cmd[@]}" apt-get install -y "$tmp_dir/$asset" ;;
        dnf) "${sudo_cmd[@]}" dnf install -y "$tmp_dir/$asset" ;;
        yum) "${sudo_cmd[@]}" yum localinstall -y "$tmp_dir/$asset" ;;
    esac
    log_success "Installed HackAI with $manager"
    cleanup_system_package_temp
    SYSTEM_PACKAGE_TMP_DIR=""
}

# Get latest release version from GitHub
get_latest_version() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "${GITHUB_API}/releases/latest" | grep '"tag_name":' | sed -E 's/.*"([^"]+)".*/\1/'
    elif command -v wget >/dev/null 2>&1; then
        wget -qO- "${GITHUB_API}/releases/latest" | grep '"tag_name":' | sed -E 's/.*"([^"]+)".*/\1/'
    else
        log_error "curl or wget required"
        exit 1
    fi
}

# Download and verify
download_binary() {
    local version="$1"
    local platform="$2"
    local ext="tar.gz"
    [[ "$platform" == windows-* ]] && ext="zip"

    local asset_name="${BINARY_NAME}-${platform}.${ext}"
    local url="https://github.com/${REPO}/releases/download/${version}/${asset_name}"
    local checksum_url="${url}.sha256"

    log_info "Downloading ${asset_name} from ${url}"

    local tmp_dir
    tmp_dir=$(mktemp -d)
    trap 'rm -rf "${tmp_dir:-}"' EXIT

    if command -v curl >/dev/null 2>&1; then
        curl -fsSL -o "${tmp_dir}/${asset_name}" "$url"
        curl -fsSL -o "${tmp_dir}/${asset_name}.sha256" "$checksum_url"
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "${tmp_dir}/${asset_name}" "$url"
        wget -q -O "${tmp_dir}/${asset_name}.sha256" "$checksum_url"
    else
        log_error "curl or wget required"
        exit 1
    fi

    log_info "Verifying checksum..."
    local expected actual
    expected=$(awk '{print $1}' "${tmp_dir}/${asset_name}.sha256" | tr '[:upper:]' '[:lower:]')
    if [[ ! "$expected" =~ ^[a-f0-9]{64}$ ]]; then
        log_error "Release checksum is missing or malformed"
        exit 1
    fi
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "${tmp_dir}/${asset_name}" | awk '{print $1}')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "${tmp_dir}/${asset_name}" | awk '{print $1}')
    else
        log_error "No SHA-256 tool found, refusing to install"
        exit 1
    fi
    if [[ "$expected" != "$actual" ]]; then
        log_error "Checksum mismatch! Expected: $expected, got: $actual"
        exit 1
    fi
    log_success "Checksum verified"

    # Extract
    log_info "Extracting..."
    if [[ "$ext" == "tar.gz" ]]; then
        tar -xzf "${tmp_dir}/${asset_name}" -C "${tmp_dir}"
    else
        unzip -q "${tmp_dir}/${asset_name}" -d "${tmp_dir}"
    fi

    # Find binary
    local binary_path
    binary_path=$(find "${tmp_dir}" \( -name "${BINARY_NAME}" -o -name "${BINARY_NAME}.exe" \) -type f | head -1)
    if [[ -z "$binary_path" ]]; then
        log_error "Binary not found in archive"
        exit 1
    fi

    echo "$binary_path"
}

# Install binary
install_binary() {
    local binary_path="$1"
    local target_dir="$2"

    if [[ ! -d "$target_dir" ]]; then
        log_info "Creating directory: $target_dir"
        if [[ "$DRY_RUN" == "true" ]]; then
            log_info "[dry-run] mkdir -p $target_dir"
        else
            mkdir -p "$target_dir"
        fi
    fi

    local target_path="${target_dir}/${BINARY_FILE_NAME}"

    if [[ -f "$target_path" && "$FORCE" != "true" ]]; then
        log_error "Binary already exists at $target_path. Use --force to overwrite."
        exit 1
    fi

    log_info "Installing to $target_path"
    if [[ "$DRY_RUN" == "true" ]]; then
        log_info "[dry-run] cp $binary_path $target_path"
        log_info "[dry-run] chmod +x $target_path"
        log_info "[dry-run] touch ${target_path}.release"
    else
        cp "$binary_path" "$target_path"
        chmod +x "$target_path"
        # Marker file so `hackai update` knows this binary was installed by the
        # release installer and is eligible for self-update.
        touch "${target_path}.release"
    fi
}

# Verify installation
verify_installation() {
    local target_dir="$1"
    local target_path="${target_dir}/${BINARY_FILE_NAME}"

    if [[ "$DRY_RUN" == "true" ]]; then
        log_info "[dry-run] would verify installation"
        return 0
    fi

    if [[ ! -x "$target_path" ]]; then
        log_error "Installation failed: $target_path not executable"
        exit 1
    fi

    # Test binary runs
    if "$target_path" --version >/dev/null 2>&1; then
        local version_output
        version_output=$("$target_path" --version 2>/dev/null || echo "unknown")
        log_success "Installation verified: $version_output"
    else
        log_warn "Binary installed but --version check failed (may be expected for dev builds)"
    fi
}

# Check PATH
check_path() {
    local target_dir="$1"
    case ":$PATH:" in
        *":$target_dir:"*) ;;
        *)
            log_warn "Installation directory $target_dir is not in your PATH"
            log_warn "Add it to your shell config:"
            log_warn "  export PATH=\"$target_dir:\$PATH\""
            ;;
    esac
}

# Main
main() {
    log_info "HackAI CLI Installer"

    local platform
    platform=$(detect_platform)
    [[ "$platform" == windows-* ]] && BINARY_FILE_NAME="${BINARY_NAME}.exe"
    log_info "Platform: $platform"

    if [[ -z "$VERSION" && "$DRY_RUN" == "true" ]]; then
        VERSION="<latest>"
        log_info "[dry-run] would fetch the latest GitHub release version"
    elif [[ -z "$VERSION" ]]; then
        log_info "Fetching latest release version..."
        VERSION=$(get_latest_version)
        if [[ -z "$VERSION" ]]; then
            log_error "Failed to fetch latest version"
            exit 1
        fi
    fi
    log_info "Version: $VERSION"

    # Check if already installed
    local existing_version=""
    if command -v "$BINARY_NAME" >/dev/null 2>&1; then
        existing_version=$("$BINARY_NAME" --version 2>/dev/null || echo "unknown")
        log_info "Existing installation: $existing_version"
        if [[ "$SYSTEM_PACKAGE" != "true" && "$FORCE" != "true" && "$existing_version" == *"$VERSION"* ]]; then
            log_success "Already up to date"
            exit 0
        fi
    fi

    if [[ "$DRY_RUN" == "true" ]]; then
        if [[ "$SYSTEM_PACKAGE" == "true" ]]; then
            local manager asset
            manager=$(detect_system_package_manager) || {
                log_error "Could not identify a supported Debian/Ubuntu or Fedora/RHEL package manager"
                return 1
            }
            case "$manager:$platform" in
                apt:linux-x86_64) asset="hackai-linux-amd64.deb" ;;
                apt:linux-aarch64) asset="hackai-linux-arm64.deb" ;;
                dnf:linux-x86_64|yum:linux-x86_64) asset="hackai-linux-x86_64.rpm" ;;
                dnf:linux-aarch64|yum:linux-aarch64) asset="hackai-linux-aarch64.rpm" ;;
                *) log_error "No native package is available for $manager on $platform"; return 1 ;;
            esac
            log_info "[dry-run] would download and verify ${asset} from release ${VERSION}"
            log_info "[dry-run] would install it with ${manager} (using sudo if needed)"
        else
            local ext="tar.gz"
            [[ "$platform" == windows-* ]] && ext="zip"
            log_info "[dry-run] would download hackai-${platform}.${ext} from GitHub release ${VERSION}"
            log_info "[dry-run] would install ${BINARY_NAME} to ${INSTALL_DIR}/${BINARY_NAME}"
            check_path "$INSTALL_DIR"
        fi
        return 0
    fi

    local installed_binary
    if [[ "$SYSTEM_PACKAGE" == "true" ]]; then
        install_system_package "$VERSION" "$platform"
        installed_binary=$(command -v "$BINARY_NAME" || true)
        if [[ -z "$installed_binary" ]]; then
            log_error "Package manager completed, but $BINARY_NAME is not on PATH"
            exit 1
        fi
        if ! "$installed_binary" --version; then
            log_error "Installed package could not run $BINARY_NAME --version"
            exit 1
        fi
    else
        local binary_path
        binary_path=$(download_binary "$VERSION" "$platform")
        install_binary "$binary_path" "$INSTALL_DIR"
        verify_installation "$INSTALL_DIR"
        check_path "$INSTALL_DIR"
        installed_binary="${INSTALL_DIR}/${BINARY_NAME}"
    fi

    log_success "HackAI CLI $VERSION installed successfully!"
    echo
    echo "Next steps:"
    echo "  1. Run 'hackai --help' to see available commands"
    echo "  2. Run 'hackai login' in a git repository to authenticate with the server"
    echo "  3. Run 'hackai track' in a git repository to start tracking"
    echo
    echo "Server URL: ${HACKAI_SERVER_URL:-https://hackai.crabby605.hackclub.app}"

    if [[ "$LOGIN" == "true" ]]; then
        if command -v git >/dev/null 2>&1 && git rev-parse --show-toplevel >/dev/null 2>&1; then
            log_info "Starting Hack Club device authorization..."
            "$installed_binary" login
        else
            log_warn "Skipping login: run the installer from a git repository, then use 'hackai login'."
        fi
    fi
}

main "$@"
