#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
source "$SCRIPT_DIR/../install-cli.sh"

TEST_DIR=$(mktemp -d)
cleanup_test() {
    cleanup_installer_temp
    rm -rf -- "$TEST_DIR"
}
trap cleanup_test EXIT

ARCHIVE_DIR="$TEST_DIR/archive"
mkdir -p "$ARCHIVE_DIR"
cat > "$ARCHIVE_DIR/hackai" <<'FAKE_HACKAI'
#!/bin/sh
printf 'hackai 0.4.5\n'
FAKE_HACKAI
chmod +x "$ARCHIVE_DIR/hackai"
tar -czf "$TEST_DIR/valid.tar.gz" -C "$ARCHIVE_DIR" hackai
if ! validate_archive_contents "$TEST_DIR/valid.tar.gz" tar.gz hackai; then
    echo "valid single-binary archive was rejected" >&2
    exit 1
fi

FIXTURE_DIR="$TEST_DIR/fixtures"
FAKE_BIN_DIR="$TEST_DIR/fake-bin"
mkdir -p "$FIXTURE_DIR" "$FAKE_BIN_DIR"
cp "$TEST_DIR/valid.tar.gz" "$FIXTURE_DIR/hackai-macos-aarch64.tar.gz"
if command -v sha256sum >/dev/null 2>&1; then
    FIXTURE_SHA=$(sha256sum "$FIXTURE_DIR/hackai-macos-aarch64.tar.gz" | awk '{print $1}')
else
    FIXTURE_SHA=$(shasum -a 256 "$FIXTURE_DIR/hackai-macos-aarch64.tar.gz" | awk '{print $1}')
fi
printf '%s  hackai-macos-aarch64.tar.gz\n' "$FIXTURE_SHA" \
    > "$FIXTURE_DIR/hackai-macos-aarch64.tar.gz.sha256"
cat > "$FAKE_BIN_DIR/curl" <<'FAKE_CURL'
#!/usr/bin/env bash
set -euo pipefail
headers=""
url=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        -D)
            headers="$2"
            shift 2
            ;;
        -o)
            shift 2
            ;;
        --proto|--connect-timeout|--max-time)
            shift 2
            ;;
        -*) shift ;;
        *) url="$1"; shift ;;
    esac
done
printf '%s\n' "$url" >> "$INSTALL_TEST_REQUESTS"
case "$url" in
    */redirect-evil)
        printf 'HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1/metadata\r\n\r\n' > "$headers"
        ;;
    *.tar.gz.sha256)
        printf 'HTTP/1.1 200 OK\r\n\r\n' > "$headers"
        asset="${url##*/}"
        asset="${asset%.sha256}"
        printf '%s  %s\n' "$INSTALL_TEST_SHA" "$asset"
        ;;
    *.tar.gz)
        printf 'HTTP/1.1 200 OK\r\n\r\n' > "$headers"
        cat "$INSTALL_TEST_FIXTURE/hackai-macos-aarch64.tar.gz"
        ;;
    */oversized)
        printf 'HTTP/1.1 200 OK\r\n\r\n' > "$headers"
        head -c 128 /dev/zero
        ;;
    */move-failure)
        printf 'HTTP/1.1 200 OK\r\n\r\n' > "$headers"
        printf 'downloaded payload'
        ;;
    *) exit 1 ;;
esac
FAKE_CURL
chmod +x "$FAKE_BIN_DIR/curl"
INSTALL_TEST_FIXTURE="$FIXTURE_DIR"
INSTALL_TEST_REQUESTS="$TEST_DIR/requests.log"
INSTALL_TEST_SHA="$FIXTURE_SHA"
export INSTALL_TEST_FIXTURE
export INSTALL_TEST_REQUESTS
export INSTALL_TEST_SHA
ORIGINAL_PATH="$PATH"
PATH="$FAKE_BIN_DIR:$PATH"
export PATH
BINARY_NAME=hackai
BINARY_FILE_NAME=hackai
download_binary v0.4.5 macos-aarch64
[[ -f "$DOWNLOADED_BINARY_PATH" ]]
[[ "$("$DOWNLOADED_BINARY_PATH" --version)" == "hackai 0.4.5" ]]
valid_release_tag v0.4.5
valid_release_tag 0.4.5-rc.1
if valid_release_tag v00.4.5 || valid_release_tag v0.4.5-rc..1 \
    || valid_release_tag v0.4.5-rc.01 || valid_release_tag 'v0.4.5/../../other'; then
    echo "malformed release tag was accepted" >&2
    exit 1
fi
if download_file https://github.com/oversized "$TEST_DIR/oversized" 64; then
    echo "oversized streamed download was accepted" >&2
    exit 1
fi
[[ ! -e "$TEST_DIR/oversized" ]]
if download_file https://github.com/redirect-evil "$TEST_DIR/redirected" 4096; then
    echo "redirect to an untrusted host was accepted" >&2
    exit 1
fi
[[ ! -e "$TEST_DIR/redirected" ]]
request_count=$(wc -l < "$INSTALL_TEST_REQUESTS" | tr -d ' ')
if [[ "$request_count" -ne 4 ]]; then
    echo "expected 4 installer download requests, got $request_count" >&2
    exit 1
fi
if allowed_download_url http://127.0.0.1/metadata \
    || allowed_download_url https://github.com.example/release \
    || allowed_download_url https://github.com:8443/release \
    || allowed_download_url https://user@github.com/release; then
    echo "untrusted download host was accepted" >&2
    exit 1
fi
PATH="$ORIGINAL_PATH"
export PATH

FAKE_MOVE_DIR="$TEST_DIR/fake-move"
mkdir "$FAKE_MOVE_DIR"
cat > "$FAKE_MOVE_DIR/mv" <<'FAKE_MOVE'
#!/bin/sh
exit 1
FAKE_MOVE
chmod +x "$FAKE_MOVE_DIR/mv"
PATH="$FAKE_MOVE_DIR:$FAKE_BIN_DIR:$ORIGINAL_PATH"
export PATH
if download_file https://github.com/move-failure "$TEST_DIR/move-failure" 4096; then
    echo "download reported success when its destination could not be written" >&2
    exit 1
fi
[[ ! -e "$TEST_DIR/move-failure" ]]
PATH="$ORIGINAL_PATH"
export PATH

printf 'unexpected' > "$ARCHIVE_DIR/extra.txt"
tar -czf "$TEST_DIR/extra.tar.gz" -C "$ARCHIVE_DIR" hackai extra.txt
if validate_archive_contents "$TEST_DIR/extra.tar.gz" tar.gz hackai; then
    echo "archive with an extra file was accepted" >&2
    exit 1
fi

if command -v zip >/dev/null 2>&1 && command -v unzip >/dev/null 2>&1; then
    (cd "$ARCHIVE_DIR" && zip -q "$TEST_DIR/valid.zip" hackai)
    if ! validate_archive_contents "$TEST_DIR/valid.zip" zip hackai; then
        echo "valid single-binary ZIP archive was rejected" >&2
        exit 1
    fi
    (cd "$ARCHIVE_DIR" && zip -q "$TEST_DIR/extra.zip" hackai extra.txt)
    if validate_archive_contents "$TEST_DIR/extra.zip" zip hackai; then
        echo "ZIP archive with an extra file was accepted" >&2
        exit 1
    fi
fi

mkdir "$TEST_DIR/bin"
printf 'sentinel' > "$TEST_DIR/sentinel"
ln -s "$TEST_DIR/sentinel" "$TEST_DIR/bin/hackai"
if validate_install_target "$TEST_DIR/bin/hackai" false; then
    echo "existing symlink was accepted without --force" >&2
    exit 1
fi
if validate_install_target "$TEST_DIR/bin/hackai" true; then
    :
else
    echo "existing symlink could not be replaced with --force" >&2
    exit 1
fi

mkdir "$TEST_DIR/bin/directory-target"
if validate_install_target "$TEST_DIR/bin/directory-target" true; then
    echo "directory destination was accepted" >&2
    exit 1
fi

printf 'not a directory' > "$TEST_DIR/not-directory"
if validate_install_directory "$TEST_DIR/not-directory"; then
    echo "non-directory install path was accepted" >&2
    exit 1
fi
ln -s "$TEST_DIR/bin" "$TEST_DIR/linked-bin"
if validate_install_directory "$TEST_DIR/linked-bin"; then
    echo "linked install directory was accepted" >&2
    exit 1
fi

printf 'replacement' > "$TEST_DIR/source"
INSTALL_DIR="$TEST_DIR/install"
mkdir "$INSTALL_DIR"
BINARY_FILE_NAME=hackai
BINARY_NAME=hackai
DRY_RUN=false
printf 'sentinel' > "$TEST_DIR/sentinel"
ln -s "$TEST_DIR/sentinel" "$INSTALL_DIR/hackai"
FORCE=false
if (install_binary "$DOWNLOADED_BINARY_PATH" "$INSTALL_DIR"); then
    echo "install overwrote an existing symlink without --force" >&2
    exit 1
fi
FORCE=true
install_binary "$DOWNLOADED_BINARY_PATH" "$INSTALL_DIR"
[[ -x "$INSTALL_DIR/hackai" ]]
[[ "$("$INSTALL_DIR/hackai" --version)" == "hackai 0.4.5" ]]
[[ "$(cat "$TEST_DIR/sentinel")" == sentinel ]]
[[ -f "$INSTALL_DIR/hackai.release" ]]

FULL_INSTALL_DIR="$TEST_DIR/full-install"
PATH="$FAKE_BIN_DIR:$ORIGINAL_PATH"
export PATH
cat > "$FAKE_BIN_DIR/uname" <<'FAKE_UNAME'
#!/usr/bin/env bash
case "${1:-}" in
    -s) printf 'Linux\n' ;;
    -m) printf 'x86_64\n' ;;
    *) exit 1 ;;
esac
FAKE_UNAME
chmod +x "$FAKE_BIN_DIR/uname"
bash "$SCRIPT_DIR/../install-cli.sh" \
    --version v0.4.5 --dir "$FULL_INSTALL_DIR" --force
[[ -x "$FULL_INSTALL_DIR/hackai" ]]
[[ "$("$FULL_INSTALL_DIR/hackai" --version)" == "hackai 0.4.5" ]]
[[ -f "$FULL_INSTALL_DIR/hackai.release" ]]

echo "installer checks passed"
