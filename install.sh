#!/usr/bin/env bash
set -euo pipefail

# ── Replay Control Installer ──────────────────────────────────────────
#
# Installs Replay Control on a Raspberry Pi running RePlayOS.
#
# Usage:
#   curl -sSL https://replaycontrol.com/install.sh | bash -s -- --ip replay.local
#   bash install.sh --ip 192.168.1.50
#   bash install.sh --dry-run
#   REPLAY_CONTROL_VERSION=v2.0.0 bash install.sh
#   REPLAY_CONTROL_VERSION=beta bash install.sh

# ── Constants ───────────────────────────────────────────────────────────────

REPO="lapastillaroja/replay-control"
PI_USER="root"
PI_PASSWORD="${PI_PASS:-replayos}"
INSTALL_DIR="/usr/local/bin"
SITE_DIR="/usr/local/share/replay"
SERVICE_NAME="replay-control"
SERVICE_FILE="/etc/systemd/system/${SERVICE_NAME}.service"
DEV_DROPIN="/etc/systemd/system/${SERVICE_NAME}.service.d/90-replay-control-dev.conf"
ENV_FILE="/etc/default/${SERVICE_NAME}"
AVAHI_FILE="/etc/avahi/services/${SERVICE_NAME}.service"

SSH_OPTS="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=10"

# ── Colors ──────────────────────────────────────────────────────────────────

if [[ -t 1 ]] && [[ -n "${TERM:-}" ]] && command -v tput &>/dev/null; then
    RED=$(tput setaf 1)
    GREEN=$(tput setaf 2)
    YELLOW=$(tput setaf 3)
    BLUE=$(tput setaf 4)
    BOLD=$(tput bold)
    RESET=$(tput sgr0)
else
    RED="" GREEN="" YELLOW="" BLUE="" BOLD="" RESET=""
fi

# ── Output helpers ──────────────────────────────────────────────────────────

info()    { echo "${BLUE}::${RESET} $*"; }
success() { echo "${GREEN}✓${RESET} $*"; }
warn()    { echo "${YELLOW}!${RESET} $*"; }
error()   { echo "${RED}✗${RESET} $*" >&2; }
fatal()   { error "$@"; exit 1; }
dry()     { echo "${YELLOW}[DRY RUN]${RESET} $*"; }

# ── Confirmation prompt (destructive actions) ──────────────────────────────

# Reads a yes/no from /dev/tty so it works even when the script is piped
# (e.g. `curl ... | bash -s -- --purge`). Returns 0 on yes, 1 otherwise.
confirm_destructive() {
    local prompt="$1"
    if $ASSUME_YES; then
        return 0
    fi
    if [[ ! -r /dev/tty ]]; then
        error "$prompt"
        error "No TTY available — re-run with --yes to confirm non-interactively."
        return 1
    fi
    local reply=""
    printf '%s%s%s [y/N] ' "${YELLOW}" "$prompt" "${RESET}" > /dev/tty
    IFS= read -r reply < /dev/tty || reply=""
    [[ "$reply" =~ ^[Yy]([Ee][Ss])?$ ]]
}

# ── Globals ─────────────────────────────────────────────────────────────────

MODE="ssh"           # ssh or local
ACTION="install"     # install or uninstall
DRY_RUN=false
PURGE_DATA=false     # uninstall additionally wipes settings, app data, and storage data
ASSUME_YES=false     # skip the destructive-action confirmation prompt
PACKAGE_REQUESTED=false
PACKAGE_FILE=""
PI_ADDR="${REPLAY_PI_ADDR:-}"
VERSION="${REPLAY_CONTROL_VERSION:-latest}"

# Candidate storage roots that may hold the .replay-control/ data dir.
# Mirrors crates/core-server/src/platform/storage.rs.
REPLAY_STORAGE_ROOTS=(/media/usb /media/nvme /media/sd)

# ── Cleanup ─────────────────────────────────────────────────────────────────

trap teardown_askpass EXIT

# ── Usage ───────────────────────────────────────────────────────────────────

usage() {
    cat <<EOF
${BOLD}Replay Control Installer${RESET}

Installs Replay Control on a Raspberry Pi running RePlayOS.
When run directly on a RePlayOS Pi, installs locally without SSH.

${BOLD}USAGE${RESET}
    install.sh [FLAGS]

${BOLD}FLAGS${RESET}
    --help              Show this help message
    --uninstall         Remove the app from a connected Pi via SSH
                        (preserves user data on storage, /var/lib/replay-control,
                        /etc/replay-control, and the env file)
    --purge             Like --uninstall but also wipes local Replay Control
                        data: /var/lib/replay-control/ (per-storage library
                        DBs + host-global external_metadata.db + cache),
                        /etc/replay-control (host settings),
                        .replay-control/ on local drives (user_data.db, downloaded
                        media, storage-id), and the env file. NFS, ROMs, saves,
                        captures, and BIOS are NOT touched.
    --yes               Skip the confirmation prompt for --purge
    --ip ADDRESS        Skip Pi discovery, use this IP address
    --pi-pass PASSWORD  SSH password for the Pi (default: "replayos")
    --version VERSION   Version to install: tag (v2.0.0), "latest", or "beta"
    --dry-run           Show what would be done without making changes
    --package [FILE]    Install on this Debian machine unless --ip is given.
                        Optionally provide a local Replay Control .deb.

${BOLD}ENVIRONMENT VARIABLES${RESET}
    REPLAY_CONTROL_VERSION  Release to install: tag, "latest" (default), or "beta"
    REPLAY_PI_ADDR          Pi address, same as --ip
    PI_PASS                 SSH password, same as --pi-pass

${BOLD}EXAMPLES${RESET}
    ${BOLD}Install latest stable via SSH:${RESET}
        bash install.sh

    ${BOLD}Install latest beta:${RESET}
        REPLAY_CONTROL_VERSION=beta bash install.sh

    ${BOLD}Install via SSH to a known IP:${RESET}
        bash install.sh --ip 192.168.1.50

    ${BOLD}Install a specific version:${RESET}
        REPLAY_CONTROL_VERSION=v2.0.0 bash install.sh


    ${BOLD}Install a local package on a Pi:${RESET}
        bash install.sh --ip replay.local --package replay-control_2.0.0_arm64.deb

    ${BOLD}Preview what would happen:${RESET}
        bash install.sh --dry-run

    ${BOLD}Pipe from curl (auto-detects if running on Pi):${RESET}
        curl -fsSL https://replaycontrol.com/install.sh | bash

    ${BOLD}Wipe everything (destructive — prompts for confirmation):${RESET}
        bash install.sh --purge

    ${BOLD}Wipe everything non-interactively (e.g. when piped from curl):${RESET}
        curl -fsSL https://replaycontrol.com/install.sh | bash -s -- --purge --yes
EOF
}

# ── Argument parsing ────────────────────────────────────────────────────────

parse_args() {
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --help|-h)
                usage
                exit 0
                ;;
            --uninstall)
                ACTION="uninstall"
                shift
                ;;
            --purge)
                ACTION="uninstall"
                PURGE_DATA=true
                shift
                ;;
            --yes|-y)
                ASSUME_YES=true
                shift
                ;;
            --ip)
                shift
                [[ $# -eq 0 ]] && fatal "Missing address after --ip"
                PI_ADDR="$1"
                shift
                ;;
            --pi-pass)
                shift
                [[ $# -eq 0 ]] && fatal "Missing password after --pi-pass"
                PI_PASSWORD="$1"
                shift
                ;;
            --package)
                PACKAGE_REQUESTED=true
                shift
                if [[ $# -gt 0 && "$1" != --* ]]; then
                    PACKAGE_FILE="$1"
                    shift
                fi
                ;;
            --version)
                shift
                [[ $# -eq 0 ]] && fatal "Missing version after --version"
                VERSION="$1"
                shift
                ;;
            --dry-run)
                DRY_RUN=true
                shift
                ;;
            *)
                fatal "Unknown option: $1 (try --help)"
                ;;
        esac
    done
    if $PACKAGE_REQUESTED && [[ "$ACTION" != install ]]; then
        fatal "--package cannot be combined with uninstall or purge"
    fi
}

# ── Release URL resolution ─────────────────────────────────────────────────

fetch_release_key() {
    curl -fsSL -o key.asc https://packages.replaycontrol.com/keys/replay-control.asc
    echo '3415121d945b137ba612bf386a3b8cc9d9a43f97a4d30438b9b6d00755d27f99  key.asc' | sha256sum -c - >&2
}

# Resolve on the target so a remote installation needs no local verifier.
catalog_version() (
    set -euo pipefail
    local work status
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cd "$work"
    status=$(curl -sSL -w '%{http_code}' -o catalog.json https://packages.replaycontrol.com/updates/releases.json)
    if [[ "$status" == 404 && "$1" == latest ]]; then
        echo v1.3.2
        exit
    fi
    [[ "$status" == 200 ]] || { echo "Release catalog unavailable ($status)" >&2; exit 1; }
    fetch_release_key
    python3 -c '
import json, pathlib
catalog = json.loads(pathlib.Path("catalog.json").read_bytes())
for name in ("payload", "signature"):
    pathlib.Path(name).write_bytes(catalog[name].encode())
'
    sqv --keyring=key.asc --signature-file=signature payload >&2
    python3 - "$1" <<'SELECT_VERSION'
import json, re, sys
with open("payload") as source:
    catalog = json.load(source)
if catalog["schema"] != 1:
    sys.exit("Unsupported release catalog")
beta = sys.argv[1] == "beta"
versions = {}
for release in catalog["releases"]:
    if release["audience"] != "public":
        continue
    version = release["version"]
    match = re.fullmatch(r"2\.(\d+)\.(\d+)(?:-beta\.(\d+))?", version)
    if match and (beta or not match[3]):
        versions[int(match[1]), int(match[2]), match[3] is None, int(match[3] or 0)] = version
if versions:
    print("v" + versions[max(versions)])
elif beta:
    sys.exit("No public RC2 beta or stable release available")
else:
    print("v1.3.2")
SELECT_VERSION
)

resolve_version() {
    if [[ "$VERSION" == beta || "$VERSION" == latest ]]; then
        if [[ "$MODE" == ssh ]]; then
            VERSION=$(run_ssh bash -s -- "$VERSION" < <(
                declare -f fetch_release_key catalog_version
                printf 'catalog_version "$1"\n'
            ))
        else
            VERSION=$(catalog_version "$VERSION")
        fi
        info "Found: $VERSION"
    fi
    [[ "$VERSION" =~ ^v2\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$ || "$VERSION" == v1.3.2 ]] ||
        fatal "No signed RC2 release found for $VERSION. Try --version beta."
}

# The RePlayOS menu requests latest. Retire this bridge when 2.0 is stable.
install_stable_v1() (
    set -euo pipefail
    local script digest
    script=$(mktemp)
    trap 'rm -f "$script"' EXIT
    curl -fsSL -o "$script" "https://github.com/$REPO/releases/download/v1.3.2/install.sh"
    if command -v sha256sum >/dev/null; then
        digest=$(sha256sum "$script")
    else
        digest=$(shasum -a 256 "$script")
    fi
    [[ ${digest%% *} == fce393e66819e20583010f391936eb94daf2d5284df875448b9dacb4bedeaac1 ]] ||
        fatal "Invalid 1.3.2 installer checksum"
    local args=(--version v1.3.2)
    if [[ "$MODE" == ssh ]]; then args+=(--ip "$PI_ADDR"); fi
    if $PACKAGE_REQUESTED; then args+=(--package); fi
    PI_PASS="$PI_PASSWORD" bash "$script" "${args[@]}"
)

install_package() {
    local destination="this machine"
    if [[ "$MODE" == ssh ]]; then
        discover_pi
        check_ssh_connectivity
        destination="$PI_ADDR"
    fi
    if $DRY_RUN; then
        dry "Would install Debian package ${PACKAGE_FILE:-from release $VERSION} on $destination"
        [[ -n "$PACKAGE_FILE" ]] || dry "Would configure signed APT updates for the release channel"
        return
    fi
    if [[ "$MODE" == ssh ]]; then setup_askpass; fi
    if [[ -z "$PACKAGE_FILE" ]]; then
        local channel=stable
        if [[ "$VERSION" == beta || "$VERSION" == *-beta.* ]]; then channel=beta; fi
        resolve_version
        if [[ "$VERSION" == v1.3.2 ]]; then
            install_stable_v1
            return
        fi
    fi
    if [[ -n "$PACKAGE_FILE" ]]; then
        install_local_file || fatal "Debian package installation failed on $destination"
        return
    fi
    if [[ "$MODE" == ssh ]]; then
        run_ssh bash -s -- "${VERSION#v}" "$channel" < <(
            declare -f fetch_release_key install_release install_verified_package
            printf 'install_release "$1" "$2"\n'
        )
    else
        install_release "${VERSION#v}" "$channel"
    fi
}

install_release() (
    set -euo pipefail
    local version=$1 arch channel=$2
    arch=$(dpkg --print-architecture)
    [[ "$arch" == arm64 || "$arch" == amd64 ]] || exit 1
    local base="https://packages.replaycontrol.com/releases/$version"
    local package="replay-control_${version}_${arch}.deb"
    local source=/etc/apt/sources.list.d/replay-control.sources
    local work file
    command -v sqv >/dev/null || { echo 'Signed installation requires Debian 13 with sqv.' >&2; exit 1; }
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cd "$work"
    if [[ -f "$source" ]] && ! grep -qxF '# Managed by Replay Control install.sh' "$source"; then
        echo "Existing custom APT source at $source. Move it aside before installing." >&2
        exit 1
    fi

    fetch_release_key
    for file in checksums.sha256 checksums.sha256.asc; do
        curl -fsSL -o "$file" "$base/$file"
    done
    sqv --keyring=key.asc --signature-file=checksums.sha256.asc checksums.sha256
    local expected
    expected=$(awk -v name="$package" '$2 == name {print $1}' checksums.sha256)
    [[ "$expected" =~ ^[0-9a-f]{64}$ ]] || { echo "Missing signed checksum for $package" >&2; exit 1; }
    curl -fsSL -o "$package" "$base/$package"
    printf '%s  %s\n' "$expected" "$package" | sha256sum -c -

    # Inline the key so changing channels requires one atomic file replacement.
    {
        echo '# Managed by Replay Control install.sh'
        echo 'Types: deb'
        echo 'URIs: https://packages.replaycontrol.com/apt'
        echo "Suites: public"
        echo 'Components: main'
        echo "Architectures: $arch"
        echo 'Signed-By:'
        sed -e 's/^$/./' -e 's/^/ /' key.asc
    } > replay-control.sources
    apt-get -o Dir::Etc::sourcelist="$work/replay-control.sources" \
        -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=false \
        --error-on=any update
    install_verified_package "$work/$package" "$version" "$channel"
    local pending
    pending=$(mktemp "${source}.XXXXXX")
    install -m 644 replay-control.sources "$pending"
    mv -f "$pending" "$source"
    echo "Configured signed public APT updates. Replay Control update preference: $channel."
)

install_local_file() {
    [[ -s "$PACKAGE_FILE" ]] || fatal "Package file not found: $PACKAGE_FILE"
    local package
    package=$(basename "$PACKAGE_FILE")
    [[ "$package" =~ ^replay-control_([0-9A-Za-z.+~-]+)_(arm64|amd64)\.deb$ ]] || fatal "Unexpected package filename: $package"
    VERSION="v${BASH_REMATCH[1]}"
    if [[ "$MODE" == ssh ]]; then
        local remote_dir
        remote_dir=$(run_ssh 'mktemp -d /tmp/replay-control.XXXXXXXXXX') || fatal "Could not stage the package"
        [[ "$remote_dir" =~ ^/tmp/replay-control\.[a-zA-Z0-9]{10}$ ]] || fatal "Invalid staging directory"
        if ! run_scp "$PACKAGE_FILE" "${PI_USER}@${PI_ADDR}:$remote_dir/$package"; then
            run_ssh "rm -f $remote_dir/$package && rmdir $remote_dir" || true
            fatal "Could not transfer package"
        fi
        local install_result=0
        run_ssh bash -s -- "$remote_dir/$package" "${VERSION#v}" \
            < <(declare -f install_verified_package; printf 'install_verified_package "$1" "$2"\n') \
            || install_result=$?
        run_ssh "rm -f $remote_dir/$package && rmdir $remote_dir" || true
        return "$install_result"
    else
        install_verified_package "$(realpath "$PACKAGE_FILE")" "${VERSION#v}"
    fi
}

install_verified_package() {
    local deb="$1"
    local app_version="$2"
    local channel="${3:-}"
    if [[ -e /etc/systemd/system/replay-control.service.d/90-replay-control-dev.conf ]]; then
        echo 'A development build is active. Run dev.sh --pi --reset before installing a package.' >&2
        return 2
    fi
    local version="$app_version"
    version=${version/-/\~}
    command -v apt-get >/dev/null && command -v dpkg-deb >/dev/null || return 1
    local arch
    arch=$(dpkg --print-architecture)
    [[ "$arch" == arm64 || "$arch" == amd64 ]] || return 1
    local was_packaged=false
    if dpkg-query -W -f='${Status}' replay-control 2>/dev/null | grep -q 'install ok installed'; then
        was_packaged=true
    fi
    [[ $(dpkg-deb --field "$deb" Package) == replay-control &&
       $(dpkg-deb --field "$deb" Architecture) == "$arch" &&
       $(dpkg-deb --field "$deb" Version) == "$version" ]] || return 2
    local apt_simulation
    if ! apt_simulation=$(apt-get -s --reinstall --allow-downgrades install "$deb" 2>&1); then
        if grep -qiE 'lock|could not get lock|resource temporarily unavailable' <<< "$apt_simulation"; then
            echo 'APT is busy. Retry when the other package operation finishes.' >&2
            return 2
        fi
        return 1
    fi
    local old_unit=/etc/systemd/system/replay-control.service
    local backup_unit=""
    if [[ -f "$old_unit" ]]; then
        backup_unit=$(mktemp)
        cp -a "$old_unit" "$backup_unit"
    fi
    if [[ -n "$backup_unit" ]]; then
        printf '%s\n' "$$" > /run/replay-control-package-migration
    fi
    local apt_result=0
    DEBIAN_FRONTEND=noninteractive apt-get --reinstall --allow-downgrades install -y "$deb" || apt_result=$?
    rm -f /run/replay-control-package-migration
    if (( apt_result != 0 )); then
        if ! $was_packaged; then
            DEBIAN_FRONTEND=noninteractive apt-get remove -y replay-control || true
        fi
        if [[ -n "$backup_unit" ]]; then
            systemctl enable replay-control.service || true
            systemctl restart replay-control.service || true
        fi
        [[ -z "$backup_unit" ]] || rm -f "$backup_unit"
        return 2
    fi
    local activated=false
    local migration_ok=true
    if [[ -n "$backup_unit" && -e /opt/replay ]]; then
        local legacy_root legacy_data legacy_settings legacy_args
        legacy_args=$(sed -n 's/^REPLAY_EXTRA_ARGS=//p' /etc/default/replay-control 2>/dev/null | tail -1 || true)
        legacy_root=$(sed -n 's/.*--storage-path[ =]\([^[:space:]]*\).*/\1/p' <<< "$legacy_args")
        legacy_root=${legacy_root#\"}
        legacy_root=${legacy_root%\"}
        legacy_data=$(sed -n 's/.*--data-dir[ =]\([^[:space:]]*\).*/\1/p' <<< "$legacy_args")
        legacy_data=${legacy_data#\"}
        legacy_data=${legacy_data%\"}
        legacy_settings=$(sed -n 's/.*--settings-path[ =]\([^[:space:]]*\).*/\1/p' <<< "$legacy_args")
        legacy_settings=${legacy_settings#\"}
        legacy_settings=${legacy_settings%\"}
        if [[ -n "$legacy_root" && ( -z "$legacy_data" || -z "$legacy_settings" ) ]]; then
            local archive_port archive_version
            archive_port=$(sed -n 's/^REPLAY_PORT=//p' /etc/default/replay-control | tail -1)
            [[ "$archive_port" =~ ^[0-9]+$ ]] || archive_port=8080
            archive_version=$(curl -kfsSL --max-time 5 "http://127.0.0.1:$archive_port/api/version" 2>/dev/null |
                sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true)
            archive_version=${archive_version/-/\~}
            if [[ -z "$archive_version" ]]; then
                echo 'Cannot determine the archive version; retry while its service is healthy.' >&2
                migration_ok=false
            elif dpkg --compare-versions "$archive_version" lt '1.3.0~beta'; then
                [[ -n "$legacy_data" ]] || legacy_data="$legacy_root/.replay-control-data"
                [[ -n "$legacy_settings" ]] || legacy_settings="$legacy_root/.replay-control"
            fi
        fi
        if ! $migration_ok || ! systemctl stop replay-control.service; then
            migration_ok=false
        elif [[ -n "$legacy_data" && "$legacy_data" != /var/lib/replay-control && -d "$legacy_data" ]]; then
            # The v1 source remains authoritative on every retry, including
            # after an interrupted copy and a period of resumed archive use.
            cp -a "$legacy_data/." /var/lib/replay-control/ || migration_ok=false
        fi
        if $migration_ok && [[ -n "$legacy_settings" && "$legacy_settings" != /etc/replay-control && -f "$legacy_settings/settings.cfg" ]]; then
            if ! mkdir -p /etc/replay-control ||
               ! cp -a "$legacy_settings/settings.cfg" /etc/replay-control/settings.cfg; then
                migration_ok=false
            fi
        fi
    fi
    if $migration_ok && [[ -n "$channel" ]]; then
        if ! systemctl stop replay-control.service ||
           ! /usr/bin/replay-control-app --set-update-channel "$channel"; then
            migration_ok=false
            if $was_packaged; then systemctl start replay-control.service || true; fi
        fi
    fi
    if $migration_ok; then
        # The old /etc unit overrides the package unit. Keep archive files
        # until the packaged service passes health.
        [[ -z "$backup_unit" ]] || rm -f "$old_unit"
        if systemctl daemon-reload &&
           systemctl enable replay-control.service &&
           systemctl restart replay-control.service; then
            activated=true
        fi
    fi
    if ! $activated; then
        echo 'Could not activate the packaged service or migrate v1 data' >&2
    fi
    local port=8443
    if [[ -f /etc/default/replay-control ]]; then
        local configured
        configured=$(sed -n 's/^REPLAY_HTTPS_PORT=//p' /etc/default/replay-control | tail -1)
        case "$configured" in
            \"*\") configured=${configured#\"}; configured=${configured%\"} ;;
            \'*\') configured=${configured#\'}; configured=${configured%\'} ;;
        esac
        [[ "$configured" =~ ^[0-9]+$ ]] && port=$configured
    fi
    local healthy=false
    if $activated; then
        for _ in {1..30}; do
            local app_ready=false
            if curl -kfsS --max-time 3 "https://127.0.0.1:$port/api/version" 2>/dev/null | grep -q "\"version\":\"$app_version\""; then
                app_ready=true
            elif curl -kfsS --max-time 3 "https://127.0.0.1:$port/storage-setup/status" 2>/dev/null | grep -Eq '"current":null|"storage_error":"[^"]' &&
                 curl -kfsS --max-time 3 "https://127.0.0.1:$port/storage-setup" >/dev/null 2>&1; then
                # A standalone package serves the local setup page before a
                # first selection, or while a configured path is unavailable.
                app_ready=true
            fi
            if $app_ready; then
                local service_pid
                service_pid=$(systemctl show -p MainPID --value replay-control.service)
                if [[ "$service_pid" =~ ^[0-9]+$ ]] &&
                   [[ $(readlink "/proc/$service_pid/exe" 2>/dev/null) == /usr/bin/replay-control-app ]]; then
                    healthy=true
                    break
                fi
            fi
            sleep 2
        done
    fi
    if ! $healthy; then
        echo 'Packaged service failed health check' >&2
        if ! $was_packaged; then
            if ! DEBIAN_FRONTEND=noninteractive apt-get remove -y replay-control; then
                echo 'Rollback could not remove the Replay Control package. Run: apt-get remove replay-control' >&2
            fi
        fi
        if [[ -n "$backup_unit" ]]; then
            cp -a "$backup_unit" "$old_unit"
            systemctl daemon-reload || true
            systemctl enable replay-control.service || true
            systemctl restart replay-control.service || true
        fi
        [[ -z "$backup_unit" ]] || rm -f "$backup_unit"
        return 2
    fi
    [[ -z "$backup_unit" ]] || rm -f "$backup_unit"
    rm -f /usr/local/bin/replay-control-app /usr/local/bin/catalog.sqlite
    rm -rf /usr/local/share/replay/site
    echo 'Replay Control Debian package installed and healthy'
    local host=localhost
    if [[ -e /opt/replay ]]; then host="$(hostname).local"; fi
    echo "Open https://$host:$port in your browser"
}

# ── Local RePlayOS detection ────────────────────────────────────────────────

is_replayos_host() {
    [[ -e /opt/replay ]]
}

# ── Pi discovery ────────────────────────────────────────────────────────────

discover_pi() {
    # Already set via --ip or REPLAY_PI_ADDR
    if [[ -n "$PI_ADDR" ]]; then
        info "Using Pi address: $PI_ADDR"
        return
    fi

    # Try mDNS
    info "Looking for your RePlay Pi on the network..."

    # Try known mDNS hostnames (RePlayOS default hostname is "replay")
    local -a mdns_names=("replay.local" "replaypi.local")

    for name in "${mdns_names[@]}"; do
        if command -v getent &>/dev/null && getent hosts "$name" &>/dev/null; then
            PI_ADDR="$name"
            success "Found Pi via mDNS: $PI_ADDR"
            return
        fi

        if command -v avahi-resolve &>/dev/null && avahi-resolve -n "$name" &>/dev/null 2>&1; then
            PI_ADDR="$name"
            success "Found Pi via Avahi: $PI_ADDR"
            return
        fi

        if ping -c 1 -W 2 "$name" &>/dev/null; then
            PI_ADDR="$name"
            success "Found Pi via ping: $PI_ADDR"
            return
        fi
    done

    # Prompt user
    if $DRY_RUN; then
        PI_ADDR="<not-discovered>"
        dry "mDNS discovery failed. Would prompt user for Pi IP address."
        return
    fi

    echo ""
    warn "Could not find your RePlay Pi automatically."
    echo "  Enter its IP address (you can find this in your router's admin page)."
    echo ""
    read -rp "  Pi IP address: " PI_ADDR
    [[ -z "$PI_ADDR" ]] && fatal "No address provided."
}

# ── SSH connectivity check ──────────────────────────────────────────────────

check_ssh_connectivity() {
    if $DRY_RUN; then
        dry "Would check SSH connectivity to $PI_ADDR:22"
        return
    fi

    info "Checking SSH connectivity to $PI_ADDR..."

    # Quick TCP check on port 22
    if command -v nc &>/dev/null; then
        if ! nc -z -w 5 "$PI_ADDR" 22 &>/dev/null; then
            fatal "Cannot connect to ${PI_ADDR}:22. Is the Pi powered on and connected to your network?"
        fi
    elif command -v bash &>/dev/null; then
        if ! (echo >/dev/tcp/"$PI_ADDR"/22) 2>/dev/null; then
            fatal "Cannot connect to ${PI_ADDR}:22. Is the Pi powered on and connected to your network?"
        fi
    fi

    success "SSH port reachable"
}

# ── SSH askpass setup ───────────────────────────────────────────────────────

setup_askpass() {
    if command -v sshpass &>/dev/null; then
        USE_SSHPASS=true
        return
    fi

    USE_SSHPASS=false
    ASKPASS_FILE="$(mktemp)"
    printf '#!/bin/sh\necho "%s"\n' "$PI_PASSWORD" > "$ASKPASS_FILE"
    chmod +x "$ASKPASS_FILE"
    export SSH_ASKPASS="$ASKPASS_FILE"
    export SSH_ASKPASS_REQUIRE="force"
    # Unset DISPLAY to avoid X11 askpass dialogs
    export DISPLAY=
}

teardown_askpass() {
    if [[ -n "${ASKPASS_FILE:-}" ]]; then
        rm -f "$ASKPASS_FILE"
        unset SSH_ASKPASS SSH_ASKPASS_REQUIRE
    fi
}

# ── Remote SSH command wrapper ──────────────────────────────────────────────

run_ssh() {
    # shellcheck disable=SC2086
    if ${USE_SSHPASS:-false}; then
        sshpass -p "$PI_PASSWORD" ssh $SSH_OPTS "${PI_USER}@${PI_ADDR}" "$@"
    else
        ssh $SSH_OPTS "${PI_USER}@${PI_ADDR}" "$@"
    fi
}

run_scp() {
    # shellcheck disable=SC2086
    if ${USE_SSHPASS:-false}; then
        sshpass -p "$PI_PASSWORD" scp $SSH_OPTS "$@"
    else
        scp $SSH_OPTS "$@"
    fi
}

# ── Uninstall / purge ───────────────────────────────────────────────────────

# Confirms the destructive --purge action up front. Aborts the script if the
# user declines. Idempotent for plain --uninstall (PURGE_DATA=false).
maybe_confirm_purge() {
    $PURGE_DATA || return 0
    $DRY_RUN && return 0
    echo ""
    warn "${BOLD}--purge${RESET}${YELLOW} will delete local Replay Control data on the Pi:${RESET}"
    echo "  - ${ENV_FILE}"
    echo "  - /etc/replay-control/  (host settings)"
    echo "  - /var/lib/replay-control/  (central per-storage library DBs)"
    for root in "${REPLAY_STORAGE_ROOTS[@]}"; do
        echo "  - ${root}/.replay-control/  (user_data.db, downloaded media, storage-id)"
    done
    echo "NFS shares, ROMs, saves, captures, and BIOS files are NOT touched."
    echo ""
    if ! confirm_destructive "Proceed with --purge?"; then
        fatal "Aborted by user"
    fi
}

uninstall_local() {
    maybe_confirm_purge

    if $DRY_RUN; then
        if command -v dpkg-query >/dev/null &&
           dpkg-query -W -f='${Status}' replay-control 2>/dev/null | grep -q 'install ok installed'; then
            dry "Would run: apt-get remove -y replay-control"
        fi
        dry "Would remove the installer-managed APT source"
        dry "Would stop and disable ${SERVICE_NAME}"
        dry "Would remove: ${SERVICE_FILE} ${AVAHI_FILE} ${INSTALL_DIR}/replay-control-app ${INSTALL_DIR}/catalog.sqlite"
        dry "Would remove: ${DEV_DROPIN}"
        dry "Would remove: ${SITE_DIR}"
        dry "Would run: systemctl daemon-reload"
        if $PURGE_DATA; then
            dry "Would remove: ${ENV_FILE}"
            dry "Would remove: /etc/replay-control/ (host settings)"
            dry "Would remove: /var/lib/replay-control/ (per-storage library DBs + host-global external_metadata.db + cache)"
            for root in "${REPLAY_STORAGE_ROOTS[@]}"; do
                dry "Would remove: ${root}/.replay-control/ (if present)"
            done
        else
            dry "Note: ${ENV_FILE} would be preserved"
        fi
        return
    fi

    info "Uninstalling locally..."
    if command -v dpkg-query >/dev/null && dpkg-query -W -f='${Status}' replay-control 2>/dev/null | grep -q 'install ok installed'; then
        DEBIAN_FRONTEND=noninteractive apt-get remove -y replay-control
    fi
    if grep -qxF '# Managed by Replay Control install.sh' /etc/apt/sources.list.d/replay-control.sources 2>/dev/null; then
        rm -f /etc/apt/sources.list.d/replay-control.sources
    fi
    systemctl stop "$SERVICE_NAME" 2>/dev/null || true
    systemctl disable "$SERVICE_NAME" 2>/dev/null || true
    rm -f "$SERVICE_FILE" "$AVAHI_FILE" "$INSTALL_DIR/replay-control-app" "$INSTALL_DIR/catalog.sqlite"
    rm -f "$DEV_DROPIN"
    rmdir "$(dirname "$DEV_DROPIN")" 2>/dev/null || true
    rm -rf "$SITE_DIR"
    systemctl daemon-reload

    if $PURGE_DATA; then
        info "Purging Replay Control data..."
        rm -f "$ENV_FILE"
        rm -rf /etc/replay-control
        if [[ -d /var/lib/replay-control ]]; then
            info "  removing /var/lib/replay-control"
            rm -rf /var/lib/replay-control
        fi
        for root in "${REPLAY_STORAGE_ROOTS[@]}"; do
            local data_dir="${root}/.replay-control"
            if [[ -d "$data_dir" ]]; then
                info "  removing ${data_dir}"
                rm -rf "$data_dir"
            fi
        done
        success "Replay Control purged (binary, service files, env file, data)"
    else
        success "Replay Control uninstalled"
    fi
}

uninstall_ssh() {
    discover_pi
    check_ssh_connectivity
    maybe_confirm_purge

    if $DRY_RUN; then
        dry "Would set up SSH_ASKPASS for password automation"
        dry "Would run uninstall commands on Pi via SSH:"
        if run_ssh "dpkg-query -W -f='\${Status}' replay-control 2>/dev/null | grep -q 'install ok installed'"; then
            dry "  - Run: apt-get remove -y replay-control"
        fi
        dry "  - Run: systemctl stop ${SERVICE_NAME}"
        dry "  - Run: systemctl disable ${SERVICE_NAME}"
        dry "  - Remove: ${SERVICE_FILE}"
        dry "  - Remove: ${DEV_DROPIN}"
        dry "  - Remove: ${AVAHI_FILE}"
        dry "  - Remove: ${INSTALL_DIR}/replay-control-app"
        dry "  - Remove: ${INSTALL_DIR}/catalog.sqlite"
        dry "  - Remove: ${SITE_DIR}/"
        dry "  - Run: systemctl daemon-reload"
        if $PURGE_DATA; then
            dry "  - Remove: ${ENV_FILE}"
            dry "  - Remove: /etc/replay-control/ (host settings)"
            dry "  - Remove: /var/lib/replay-control/ (per-storage library DBs + host-global external_metadata.db + cache)"
            for root in "${REPLAY_STORAGE_ROOTS[@]}"; do
                dry "  - Remove: ${root}/.replay-control/ (if present)"
            done
        else
            dry "  Note: ${ENV_FILE} would be preserved"
        fi
        return
    fi

    setup_askpass

    if $PURGE_DATA; then
        info "Purging Replay Control from Pi (binary, service files, env file, data)..."
    else
        info "Uninstalling from Pi..."
    fi

    # Pass PURGE_DATA into the remote script via env. Storage roots are
    # hard-coded on the remote side because the array can't cross the
    # heredoc boundary cleanly.
    run_ssh PURGE_DATA="$PURGE_DATA" bash -s <<'REMOTE_UNINSTALL'
set -euo pipefail

if dpkg-query -W -f='${Status}' replay-control 2>/dev/null | grep -q 'install ok installed'; then
    DEBIAN_FRONTEND=noninteractive apt-get remove -y replay-control
fi
if grep -qxF '# Managed by Replay Control install.sh' /etc/apt/sources.list.d/replay-control.sources 2>/dev/null; then
    rm -f /etc/apt/sources.list.d/replay-control.sources
fi
systemctl stop replay-control 2>/dev/null || true
systemctl disable replay-control 2>/dev/null || true
rm -f /etc/systemd/system/replay-control.service
rm -f /etc/systemd/system/replay-control.service.d/90-replay-control-dev.conf
rmdir /etc/systemd/system/replay-control.service.d 2>/dev/null || true
rm -f /etc/avahi/services/replay-control.service
rm -f /usr/local/bin/replay-control-app
rm -f /usr/local/bin/catalog.sqlite
rm -rf /usr/local/share/replay
systemctl daemon-reload

if [[ "${PURGE_DATA:-false}" == "true" ]]; then
    rm -f /etc/default/replay-control
    rm -rf /etc/replay-control
    if [[ -d /var/lib/replay-control ]]; then
        echo "Removing /var/lib/replay-control/"
        rm -rf /var/lib/replay-control
    fi
    for root in /media/usb /media/nvme /media/sd; do
        if [[ -d "${root}/.replay-control" ]]; then
            echo "Removing ${root}/.replay-control/"
            rm -rf "${root}/.replay-control"
        fi
    done
    echo "Replay Control fully purged."
else
    echo "Note: /etc/default/replay-control was preserved (remove manually if desired)"
fi
REMOTE_UNINSTALL

    teardown_askpass

    if $PURGE_DATA; then
        success "Replay Control purged from Pi"
    else
        success "Replay Control uninstalled from Pi"
    fi
}

# ── Main ────────────────────────────────────────────────────────────────────

main() {
    parse_args "$@"

    echo ""
    echo "${BOLD}Replay Control Installer${RESET}"
    if $DRY_RUN; then
        echo "${YELLOW}(dry run -- no changes will be made)${RESET}"
    fi
    echo ""

    # A local package can be installed before any storage selection exists.
    if [[ "$MODE" == "ssh" ]] && [[ -z "$PI_ADDR" ]]; then
        if is_replayos_host; then
            MODE="local"
            info "Detected RePlayOS — running locally (no SSH needed)"
        elif $PACKAGE_REQUESTED; then
            command -v dpkg >/dev/null && [[ $(dpkg --print-architecture) =~ ^(arm64|amd64)$ ]] ||
                fatal "Local installation requires arm64 or amd64 Debian. Use --ip to target a Pi."
            MODE="local"
            info "Installing the Debian package on this machine"
        fi
    fi

    if [[ "$ACTION" == install ]]; then
        install_package
    elif [[ "$MODE" == local ]]; then
        uninstall_local
    else
        uninstall_ssh
    fi
}

main "$@"
