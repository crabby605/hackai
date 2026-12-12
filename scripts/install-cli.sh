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

    # Install and authenticate the current project folder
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
BINARY_TMP_DIR=""
DOWNLOADED_BINARY_PATH=""

cleanup_installer_temp() {
    if [[ -n "$SYSTEM_PACKAGE_TMP_DIR" ]]; then
        rm -rf -- "$SYSTEM_PACKAGE_TMP_DIR"
    fi
    if [[ -n "$BINARY_TMP_DIR" ]]; then
        rm -rf -- "$BINARY_TMP_DIR"
    fi
}
trap cleanup_installer_temp EXIT

while [[ $# -gt 0 ]]; do
    case $1 in
        --version)
            if [[ $# -lt 2 ]]; then
                log_error "--version requires a release tag such as v0.4.5"
                exit 1
            fi
            VERSION="$2"
            shift 2
            ;;
        --dir)
            if [[ $# -lt 2 || -z "$2" ]]; then
                log_error "--dir requires a non-empty directory"
                exit 1
            fi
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
    local url="$1" destination="$2" limit="$3" status size header_size headers body code location redirect
    local current="$url"
    if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
        log_error "curl or wget required"
        return 1
    fi
    if ! allowed_download_url "$current"; then
        log_error "Refusing an untrusted download URL"
        return 1
    fi
    headers=$(mktemp "${destination}.headers.XXXXXX") || return 1
    body=$(mktemp "${destination}.body.XXXXXX") || { rm -f -- "$headers"; return 1; }
    for ((redirect = 0; redirect <= 5; redirect++)); do
        : > "$headers"
        : > "$body"
        if command -v curl >/dev/null 2>&1; then
            if curl -sS --proto '=https' --retry 2 --connect-timeout 10 --max-time 120 \
                -D "$headers" -o - "$current" | head -c "$((limit + 1))" > "$body"; then
                status=0
            else
                status=$?
            fi
        else
            if wget -q --https-only --max-redirect=0 --server-response \
                --tries=3 --timeout=30 -O - "$current" 2> "$headers" \
                | head -c "$((limit + 1))" > "$body"; then
                status=0
            else
                status=$?
            fi
        fi
        size=$(wc -c < "$body" | tr -d ' ')
        header_size=$(wc -c < "$headers" | tr -d ' ')
        if [[ "$header_size" -gt 65536 ]]; then
            rm -f -- "$headers" "$body"
            log_error "Download response headers exceed the 65536-byte size limit"
            return 1
        fi
        if [[ "$size" -gt "$limit" ]]; then
            rm -f -- "$headers" "$body"
            log_error "Download exceeds the ${limit}-byte size limit"
            return 1
        fi
        code=$(awk '$1 ~ /^HTTP\// { code=$2 } END { print code }' "$headers")
        if [[ "$code" =~ ^2[0-9][0-9]$ ]]; then
            if [[ "$status" -ne 0 ]]; then
                rm -f -- "$headers" "$body"
                log_error "Download failed"
                return 1
            fi
            if ! mv -f -- "$body" "$destination"; then
                rm -f -- "$headers" "$body"
                log_error "Could not save the downloaded file"
                return 1
            fi
            rm -f -- "$headers"
            return 0
        fi
        if [[ "$code" =~ ^(301|302|303|307|308)$ ]]; then
            location=$(awk 'tolower($1) == "location:" { sub(/^[^:]*:[[:space:]]*/, ""); sub(/\r$/, ""); value=$0 } END { print value }' "$headers")
            if [[ -z "$location" || "${#location}" -gt 2048 ]] \
                || ! allowed_download_url "$location"; then
                rm -f -- "$headers" "$body"
                log_error "Refusing an untrusted or missing download redirect"
                return 1
            fi
            current="$location"
            continue
        fi
        rm -f -- "$headers" "$body"
        log_error "Download returned HTTP ${code:-unknown}"
        return 1
    done
    rm -f -- "$headers" "$body"
    log_error "Download exceeded the redirect limit"
    return 1
}

allowed_download_url() {
    [[ "$1" =~ ^https://(api\.github\.com|github\.com|release-assets\.githubusercontent\.com|objects\.githubusercontent\.com)/[^[:cntrl:]]*$ ]]
}

valid_release_tag() {
    local tag="$1" version core prerelease part
    version="${tag#v}"
    [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || return 1
    core="${version%%-*}"
    IFS='.' read -r -a core_parts <<< "$core"
    [[ "${#core_parts[@]}" -eq 3 ]] || return 1
    for part in "${core_parts[@]}"; do
        [[ "$part" =~ ^(0|[1-9][0-9]*)$ ]] || return 1
    done
    if [[ "$version" == *-* ]]; then
        prerelease="${version#*-}"
        [[ -n "$prerelease" ]] || return 1
        IFS='.' read -r -a prerelease_parts <<< "$prerelease"
        for part in "${prerelease_parts[@]}"; do
            [[ -n "$part" ]] || return 1
            [[ "$part" =~ ^[0-9A-Za-z-]+$ ]] || return 1
            if [[ "$part" =~ ^[0-9]+$ ]]; then
                [[ "$part" == "0" || ! "$part" =~ ^0 ]] || return 1
            fi
        done
    fi
}

validate_archive_contents() {
    local archive="$1" extension="$2" expected="$3" entries
    case "$extension" in
        tar.gz) entries=$(tar -tzf "$archive") || return 1 ;;
        zip) entries=$(unzip -Z1 "$archive") || return 1 ;;
        *) return 1 ;;
    esac
    [[ "$entries" == "$expected" ]]
}

validate_install_target() {
    local target_path="$1" force="$2"
    if [[ -d "$target_path" ]]; then
        log_error "Cannot install the HackAI binary because $target_path is a directory"
        return 1
    fi
    if [[ ( -e "$target_path" || -L "$target_path" ) && "$force" != "true" ]]; then
        log_error "A file already exists at $target_path. Use --force to overwrite."
        return 1
    fi
}

validate_install_directory() {
    local target_dir="$1"
    if [[ -L "$target_dir" ]]; then
        log_error "Refusing to install through a linked directory: $target_dir"
        return 1
    fi
    if [[ -e "$target_dir" && ! -d "$target_dir" ]]; then
        log_error "Install path is not a directory: $target_dir"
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
    download_file "$url" "$tmp_dir/$asset" 104857600
    download_file "$url.sha256" "$tmp_dir/$asset.sha256" 4096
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
    cleanup_installer_temp
    SYSTEM_PACKAGE_TMP_DIR=""
}

# Get latest release version from GitHub
get_latest_version() {
    local metadata tag
    metadata=$(mktemp)
    if ! download_file "${GITHUB_API}/releases/latest" "$metadata" 1048576; then
        rm -f -- "$metadata"
        return 1
    fi
    tag=$(grep '"tag_name":' "$metadata" | sed -E 's/.*"([^"]+)".*/\1/' | head -n 1)
    rm -f -- "$metadata"
    if ! valid_release_tag "$tag"; then
        log_error "GitHub returned an invalid release tag"
        return 1
    fi
    printf '%s\n' "$tag"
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

    if [[ -n "$BINARY_TMP_DIR" ]]; then
        rm -rf -- "$BINARY_TMP_DIR"
    fi
    local tmp_dir
    tmp_dir=$(mktemp -d)
    BINARY_TMP_DIR="$tmp_dir"

    if command -v curl >/dev/null 2>&1; then
        download_file "$url" "${tmp_dir}/${asset_name}" 50000000
        download_file "$checksum_url" "${tmp_dir}/${asset_name}.sha256" 4096
    elif command -v wget >/dev/null 2>&1; then
        download_file "$url" "${tmp_dir}/${asset_name}" 50000000
        download_file "$checksum_url" "${tmp_dir}/${asset_name}.sha256" 4096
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
        if ! validate_archive_contents "${tmp_dir}/${asset_name}" "$ext" "$BINARY_NAME"; then
            log_error "Release archive must contain only ${BINARY_NAME}"
            exit 1
        fi
        tar -xzf "${tmp_dir}/${asset_name}" -C "${tmp_dir}"
    else
        if ! validate_archive_contents "${tmp_dir}/${asset_name}" "$ext" "$BINARY_FILE_NAME"; then
            log_error "Release archive must contain only ${BINARY_FILE_NAME}"
            exit 1
        fi
        unzip -q "${tmp_dir}/${asset_name}" -d "${tmp_dir}"
    fi

    # Find binary
    local binary_path
    binary_path=$(find "${tmp_dir}" \( -name "${BINARY_NAME}" -o -name "${BINARY_NAME}.exe" \) -type f | head -1)
    if [[ -z "$binary_path" ]]; then
        log_error "Binary not found in archive"
        exit 1
    fi

    DOWNLOADED_BINARY_PATH="$binary_path"
}

# Install binary
install_binary() {
    local binary_path="$1"
    local target_dir="$2"

    if ! validate_install_directory "$target_dir"; then
        exit 1
    fi
    if [[ ! -d "$target_dir" ]]; then
        log_info "Creating directory: $target_dir"
        if [[ "$DRY_RUN" == "true" ]]; then
            log_info "[dry-run] mkdir -p $target_dir"
        else
            mkdir -p "$target_dir"
        fi
    fi
    if [[ "$DRY_RUN" != "true" ]] && ! validate_install_directory "$target_dir"; then
        exit 1
    fi

    local target_path="${target_dir}/${BINARY_FILE_NAME}"
    if ! validate_install_target "$target_path" "$FORCE"; then
        exit 1
    fi

    log_info "Installing to $target_path"
    if [[ "$DRY_RUN" == "true" ]]; then
        log_info "[dry-run] cp $binary_path $target_path"
        log_info "[dry-run] chmod +x $target_path"
        log_info "[dry-run] touch ${target_path}.release"
    else
        local staged_path
        if ! staged_path=$(mktemp "${target_path}.hackai-install-tmp.XXXXXX"); then
            log_error "Could not create a secure staging file beside $target_path"
            exit 1
        fi
        if ! install -m 0755 "$binary_path" "$staged_path"; then
            rm -f -- "$staged_path"
            log_error "Could not stage the HackAI binary"
            exit 1
        fi
        if ! mv -f "$staged_path" "$target_path"; then
            rm -f -- "$staged_path"
            log_error "Could not install the HackAI binary"
            exit 1
        fi
        # Marker file so `hackai update` knows this binary was installed by the
        # release installer and is eligible for self-update.
        local staged_marker
        if ! staged_marker=$(mktemp "${target_path}.release.hackai-install-tmp.XXXXXX"); then
            log_error "Binary installed, but could not create the release marker"
            exit 1
        fi
        if ! mv -f "$staged_marker" "${target_path}.release"; then
            rm -f -- "$staged_marker"
            log_error "Binary installed, but could not write the release marker"
            exit 1
        fi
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
    if [[ "$VERSION" != "<latest>" ]] && ! valid_release_tag "$VERSION"; then
        log_error "Invalid release tag: $VERSION"
        exit 1
    fi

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
            download_binary "$VERSION" "$platform"
            binary_path="$DOWNLOADED_BINARY_PATH"
        install_binary "$binary_path" "$INSTALL_DIR"
        verify_installation "$INSTALL_DIR"
        check_path "$INSTALL_DIR"
        installed_binary="${INSTALL_DIR}/${BINARY_NAME}"
    fi

    log_success "HackAI CLI $VERSION installed successfully!"
    echo
    echo "Next steps:"
    echo "  1. Run 'hackai --help' to see available commands"
    echo "  2. Run 'hackai login' in the project folder to connect your account"
    echo "  3. Run 'hackai track' in any folder you want to track (Git is optional)"
    echo
    echo "Server URL: ${HACKAI_SERVER_URL:-https://hackai.crabby605.hackclub.app}"

    if [[ "$LOGIN" == "true" ]]; then
        if command -v git >/dev/null 2>&1 && git rev-parse --show-toplevel >/dev/null 2>&1; then
            log_info "Starting Hack Club device authorization..."
            "$installed_binary" login
        else
            log_warn "Skipping automatic login outside a Git checkout. In your project folder, run 'hackai track' and 'hackai login' when ready."
        fi
    fi
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    main "$@"
fi
