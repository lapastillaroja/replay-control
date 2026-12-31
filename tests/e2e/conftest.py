"""
Shared fixtures for auto-update e2e tests.

Works against either a real Pi (via SSH) or a container (via docker/podman exec).

Usage:
    # Against Pi:
    PI_IP=192.168.10.30 python -m pytest tests/e2e/ -v

    # Against container:
    CONTAINER=replay-test python -m pytest tests/e2e/ -v

    # Against localhost (e.g., dev server):
    APP_URL=http://localhost:8091 python -m pytest tests/e2e/ -v
"""

import atexit
from contextlib import contextmanager
import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, Request, build_opener, urlopen

import pytest
from playwright.sync_api import TimeoutError as PlaywrightTimeoutError
from playwright.sync_api import sync_playwright

# Container name (if set, use docker/podman exec instead of SSH)
CONTAINER = os.environ.get("CONTAINER", "")
CONTAINER_ENGINE = os.environ.get("CONTAINER_ENGINE", "")

# App URL
PI_IP = os.environ.get("PI_IP", "192.168.10.30")
DEFAULT_HTTP_PORT = "8080"
DEFAULT_HTTPS_PORT = "8443"
PI_URL = os.environ.get(
    "APP_URL",
    f"https://{PI_IP}:{DEFAULT_HTTPS_PORT}"
    if not CONTAINER
    else f"http://127.0.0.1:{DEFAULT_HTTP_PORT}",
)

# SSH settings (Pi mode only)
PI_HOST = os.environ.get("PI_HOST", "replay.local")
PI_USER = "root"
PI_PASS = "replayos"

# Mock server versions (derived from Cargo.toml)
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "container"))
from mock_catalog import MOCK_BETA_VERSION, MOCK_STABLE_VERSION  # noqa: E402

# CSS selectors
SEL_BANNER = ".update-banner"
SEL_UPDATING_PAGE = ".updating-page"
SEL_HYDRATED_UPDATE_CONTROLS = ".update-controls-row.is-hydrated"
SEL_BETA = ".update-controls-row .update-beta"


class _NoRedirect(HTTPRedirectHandler):
    """Surface 3xx responses as HTTPError instead of following them, so tests
    can assert on the redirect status + Location."""

    def redirect_request(self, *_args, **_kwargs):
        return None


_NO_REDIRECT_OPENER = build_opener(_NoRedirect)


def _detect_engine() -> str:
    if CONTAINER_ENGINE:
        return CONTAINER_ENGINE
    for engine in ["podman", "docker"]:
        try:
            subprocess.run([engine, "--version"], capture_output=True, timeout=5)
            return engine
        except (FileNotFoundError, subprocess.TimeoutExpired):
            continue
    return "docker"


# SSH password is fed to ssh via SSH_ASKPASS instead of sshpass — same trick
# dev.sh uses, removes the system dep. The askpass file is created lazily on
# first use and removed at interpreter exit.
_ASKPASS_PATH: str | None = None


def _askpass_path() -> str:
    global _ASKPASS_PATH
    if _ASKPASS_PATH is None:
        fd, path = tempfile.mkstemp(prefix="e2e-askpass-", suffix=".sh")
        with os.fdopen(fd, "w") as f:
            f.write(f'#!/bin/sh\necho "{PI_PASS}"\n')
        os.chmod(path, stat.S_IRWXU)
        atexit.register(lambda p=path: os.path.exists(p) and os.unlink(p))
        _ASKPASS_PATH = path
    return _ASKPASS_PATH


def _ssh_env() -> dict:
    env = os.environ.copy()
    env["SSH_ASKPASS"] = _askpass_path()
    env["SSH_ASKPASS_REQUIRE"] = "force"
    env["DISPLAY"] = ""
    return env


def exec_cmd(cmd: str, timeout: int = 30) -> str:
    """Run a command on the target (Pi via SSH or container via exec)."""
    if CONTAINER:
        engine = _detect_engine()
        result = subprocess.run(
            [engine, "exec", CONTAINER, "bash", "-c", cmd],
            capture_output=True, text=True, timeout=timeout,
        )
    else:
        result = subprocess.run(
            [
                "ssh",
                "-o", "StrictHostKeyChecking=no",
                "-o", "UserKnownHostsFile=/dev/null",
                "-o", "LogLevel=ERROR",
                f"{PI_USER}@{PI_HOST}", cmd,
            ],
            capture_output=True, text=True, timeout=timeout, env=_ssh_env(),
        )
    return result.stdout.strip()


def get_pi_version() -> dict:
    raw = exec_cmd(f"curl -s http://localhost:{DEFAULT_HTTP_PORT}/api/version")
    return json.loads(raw)


@contextmanager
def debug_insider_access():
    """Enable access for the next restart in a disposable debug container."""
    assert CONTAINER and os.getenv("BUILD_PROFILE") == "debug"
    exec_cmd("echo 'export REPLAY_CONTROL_TEST_INSIDERS=1' >> /etc/default/replay-control")
    try:
        yield
    finally:
        exec_cmd("sed -i '/REPLAY_CONTROL_TEST_INSIDERS/d' /etc/default/replay-control")


def set_channel(channel: str):
    exec_cmd(
        f'sed -i "/^update_channel/d" /media/usb/.replay-control/settings.cfg 2>/dev/null; '
        f'echo \'update_channel = "{channel}"\' >> /media/usb/.replay-control/settings.cfg; '
        "systemctl restart replay-control"
    )
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        try:
            get_pi_version()
            return
        except Exception:
            time.sleep(0.5)
    raise RuntimeError("Replay Control did not restart after changing update channel")


def clean_update_state():
    exec_cmd(
        "rm -rf /var/tmp/replay-control-update "
        "/var/tmp/replay-control-update.lock 2>/dev/null; "
        'sed -i "/^skipped_version/d" '
        "/media/usb/.replay-control/settings.cfg 2>/dev/null"
    )


# ── Helpers for tests ────────────────────────────────────────────


def goto_settings(page):
    """Navigate to /settings and wait for the update controls to be hydrated."""
    goto_hydrated(page, "/settings?section=settings-updates")
    page.locator(".modern-settings #settings-updates").wait_for()
    page.locator(SEL_HYDRATED_UPDATE_CONTROLS).wait_for(timeout=15000)
    page.locator(".update-controls-row .update-early").wait_for(timeout=10000)


def click_check(page):
    """Click the 'Check for Updates' button."""
    page.locator(SEL_HYDRATED_UPDATE_CONTROLS).get_by_role("button", name="Check").click()


def wait_for_banner(page, timeout=30000):
    """Wait for the update banner to appear and return the locator."""
    banner = page.locator(SEL_BANNER)
    banner.wait_for(timeout=timeout)
    return banner


def wait_for_banner_text(page, text: str, timeout=30000):
    """Wait for the offered version, which can also appear in release notes."""
    from playwright.sync_api import expect

    banner = wait_for_banner(page, timeout=timeout)
    expect(banner.locator(".update-banner-title")).to_contain_text(text, timeout=timeout)
    return banner


def click_update_now(page):
    """Click 'Update Now' and wait for navigation to /updating."""
    page.locator("a").filter(has_text="Update Now").click()
    page.wait_for_url("**/updating", timeout=5000)


# ── Fixtures ─────────────────────────────────────────────────────


@pytest.fixture(scope="session")
def browser():
    """Session-scoped browser — launched once, shared across all tests.

    Engine selectable via PLAYWRIGHT_BROWSER (chromium|webkit|firefox); defaults
    to chromium. webkit is the closest local proxy for iOS Safari (bfcache,
    swipe-back/page-cache behavior).
    """
    engine = os.environ.get("PLAYWRIGHT_BROWSER", "chromium")
    with sync_playwright() as p:
        b = getattr(p, engine).launch(headless=True)
        yield b
        b.close()


# Console messages that are network noise, not JS errors — a 404 for an
# unmatched game's box art surfaces as a console "error" but is not a script
# fault. Extend only with justification.
CONSOLE_IGNORE_SUBSTRINGS = (
    "Failed to load resource",  # network 404/500 for an <img>/asset, not JS
    # SSE transport noise: in the device-test container, storage never becomes
    # "ready", so an SSE request mid-transition can get the HTML catch-all
    # instead of text/event-stream. Browser-emitted, not a script fault.
    "EventSource's response has a MIME type",
    # A test that restarts the service aborts the open page's in-flight WASM
    # fetch; a load abort is not a script fault.
    "WebAssembly compilation aborted",
)


def _is_ignored(text: str) -> bool:
    return any(ignore in (text or "") for ignore in CONSOLE_IGNORE_SUBSTRINGS)


def _is_console_offender(msg) -> bool:
    return msg.type in ("error", "warning") and not _is_ignored(msg.text)


@pytest.fixture()
def page(browser):
    """Per-test browser page with automatic cleanup.

    Also fails the test if the page logs any JS console error/warning or throws
    an uncaught exception (pageerror). Network resource 404s are filtered (see
    CONSOLE_IGNORE_SUBSTRINGS); real script faults are not.
    """
    context = browser.new_context(ignore_https_errors=True)
    p = context.new_page()
    offenders: list[str] = []

    def record_console(msg):
        if _is_console_offender(msg):
            offenders.append(f"console.{msg.type}: {msg.text}")

    def record_pageerror(exc):
        # Filter the same transport/load-abort noise (e.g. a WASM fetch aborted
        # by a deliberate service restart); real exceptions aren't in the list.
        if not _is_ignored(str(exc)):
            offenders.append(f"pageerror: {exc}")

    p.on("console", record_console)
    p.on("pageerror", record_pageerror)
    yield p
    context.close()
    assert not offenders, "JS console errors/warnings during test:\n  " + "\n  ".join(offenders)


@pytest.fixture(scope="session")
def pi_url():
    return PI_URL


@pytest.fixture()
def clean_pi():
    """Ensure target is in a clean state before each test."""
    _require_container()
    clean_update_state()
    set_channel("beta")
    time.sleep(2)
    yield
    clean_update_state()
    set_channel("stable")


# ── Library seeding helpers (container only) ─────────────────────────
#
# The container boots in standalone mode (`--storage-path /media/usb`), so auth
# is bypassed and every server fn / page is reachable without a session. These
# helpers seed a tiny on-disk library (ROMs + captures + recents + manuals)
# directly under /media/usb so feature tests have something to act on, then
# wait for the background scan to make the seeded ROM queryable.
#
# Paths mirror `StorageLocation` in
# crates/core-server/src/platform/storage.rs:
#   roms      -> /media/usb/roms/<system>/<file>
#   captures  -> /media/usb/captures/<system>/<rom>_<ts>.png
#   recents   -> /media/usb/roms/_recent/<system>@<rom>.rec   (content = rom path)
#   manuals   -> /media/usb/.replay-control/manuals/<system>/ (written by upload)

STORAGE_ROOT = "/media/usb"
ROMS_DIR = f"{STORAGE_ROOT}/roms"
CAPTURES_DIR = f"{STORAGE_ROOT}/captures"
RECENTS_DIR = f"{ROMS_DIR}/_recent"
FAVORITES_DIR = f"{ROMS_DIR}/_favorites"
RC_DIR = f"{STORAGE_ROOT}/.replay-control"
MANUALS_DIR = f"{RC_DIR}/manuals"
MEDIA_DIR = f"{RC_DIR}/media"

# A minimal valid 1x1 PNG so a seeded capture renders as a real image.
PNG_1X1_B64 = (
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
)


def _require_container():
    if not CONTAINER:
        pytest.skip("library-seeding e2e mutates container storage; container only")


def wait_hydrated(page, timeout: int = 30000):
    """Wait for the global loading overlay to hide — the reliable 'app is
    interactive' signal. Until it hides the Leptos router hasn't attached its
    click interceptor (see CLAUDE.md). `wait_for(state="hidden")` also resolves
    immediately if the overlay is absent, so no presence check is needed."""
    page.locator(".initial-loading-shell").wait_for(state="hidden", timeout=timeout)


def wait_until(predicate, timeout: float = 10, interval: float = 0.3):
    """Poll `predicate` until it returns truthy or `timeout` seconds elapse.
    Returns the truthy value, or None on timeout (callers assert on the real
    state afterwards). Centralizes the disk/state polling the feature tests do
    after an async UI action lands."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(interval)
    return None


def goto_hydrated(page, path: str, timeout: int = 30000):
    """Navigate to an app path and wait for hydration. `path` may be absolute or
    app-relative (joined onto PI_URL)."""
    url = path if path.startswith("http") else f"{PI_URL}{path}"
    page.goto(url, wait_until="load", timeout=timeout)
    wait_hydrated(page, timeout)


def confirm_in_app_dialog(page, button_name: str | None = None):
    """Confirm the shared in-app confirmation dialog."""
    dialog = page.locator(".app-confirm-dialog")
    dialog.wait_for(state="visible", timeout=5000)
    if button_name:
        dialog.get_by_role("button", name=button_name).click()
    else:
        dialog.locator("button").last.click()
    dialog.wait_for(state="hidden", timeout=5000)


def wait_for_app(timeout: int = 90):
    """Block until the app answers /api/version."""
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        try:
            with urlopen(f"{PI_URL}/api/version", timeout=2) as resp:
                if resp.status == 200:
                    return
        except Exception as exc:  # noqa: BLE001
            last = exc
        time.sleep(0.5)
    raise AssertionError(f"app did not become ready at {PI_URL}: {last}")


def exec_checked(cmd: str, timeout: int = 30) -> str:
    """Like exec_cmd, but fail loudly if the command exits non-zero."""
    engine = CONTAINER_ENGINE or _detect_engine()
    result = subprocess.run(
        [engine, "exec", CONTAINER, "bash", "-c", cmd],
        capture_output=True, text=True, timeout=timeout, check=False,
    )
    if result.returncode != 0:
        raise AssertionError(
            f"container command failed ({result.returncode})\n"
            f"cmd: {cmd}\nstdout:\n{result.stdout}\nstderr:\n{result.stderr}"
        )
    return result.stdout.strip()


def container_logs() -> str:
    engine = CONTAINER_ENGINE or _detect_engine()
    result = subprocess.run(
        [engine, "logs", CONTAINER],
        capture_output=True, text=True, timeout=30, check=False,
    )
    return result.stdout + result.stderr


def new_logs_since(previous_logs: str) -> str:
    """Return only the log text appended since the `previous_logs` snapshot."""
    current = container_logs()
    return current[len(previous_logs):] if current.startswith(previous_logs) else current


def wait_for_new_log(previous_logs: str, pattern: str, timeout: int = 120) -> str:
    """Wait for `pattern` to appear in logs emitted after `previous_logs`."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        new = new_logs_since(previous_logs)
        if pattern in new:
            return new
        time.sleep(0.5)
    raise AssertionError(f"timed out waiting for log pattern: {pattern!r}")


class ActivityStream:
    """Reader for the `/sse/activity` server-sent-event stream.

    Each event is a JSON object with a `type` (Idle / Rebuild / Identity / ...).
    Used to assert background work transitions and to wait for the activity slot
    to free up before triggering maintenance actions.
    """

    def __init__(self, timeout: int = 30):
        self.timeout = timeout
        self.response = None

    def __enter__(self):
        self.response = urlopen(f"{PI_URL}/sse/activity", timeout=self.timeout)
        return self

    def __exit__(self, *_):
        if self.response is not None:
            self.response.close()

    def next_event(self) -> dict:
        data_lines: list[str] = []
        while True:
            try:
                raw = self.response.readline()
            except Exception as exc:  # noqa: BLE001
                raise AssertionError("timed out waiting for activity SSE event") from exc
            if not raw:
                raise AssertionError("activity SSE stream closed")
            line = raw.decode("utf-8", errors="replace").strip()
            if line.startswith("data:"):
                data_lines.append(line[len("data:"):].strip())
            elif not line and data_lines:
                return json.loads("\n".join(data_lines))

    def wait_for(self, predicate, timeout: int = 30) -> dict:
        deadline = time.monotonic() + timeout
        events = []
        while time.monotonic() < deadline:
            event = self.next_event()
            events.append(event)
            if predicate(event):
                return event
        raise AssertionError(f"timed out waiting for activity; events={events!r}")


def wait_for_activity_idle(timeout: int = 45):
    """Best-effort wait until /api/core/status reports activity 'idle'.

    A freshly restarted app runs scan + background identity hashing; the
    maintenance server fns (clear images, cleanup, etc.) refuse to start while any
    activity owns the slot. Polls the typed status contract rather than the
    activity SSE stream. Returns quietly on timeout — callers use it only to let
    background work settle, so it is safe to call unwrapped.
    """
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if library_status().get("activity") == "idle":
            return
        time.sleep(0.3)


def library_status() -> dict:
    """GET /api/core/status -> the full library-state payload
    ({"ready", "scanning", "total_roms", "activity", "systems"}), or {} on error.
    """
    try:
        with urlopen(f"{PI_URL}/api/core/status", timeout=5) as resp:
            return json.load(resp)
    except Exception:  # noqa: BLE001
        return {}


def wait_for_library_ready(expect_systems=(), timeout: int = 120) -> dict:
    """Wait for startup and scanning to finish with all expected systems Fresh.

    Existing rows can already look fresh before the boot scan starts, so also
    require the top-level ready flag. Return the final core status payload.
    """
    deadline = time.monotonic() + timeout
    expect = list(expect_systems)
    payload = {}
    while time.monotonic() < deadline:
        payload = library_status()
        systems = payload.get("systems", {})
        expected_fresh = all(systems.get(s, {}).get("state") == "Fresh" for s in expect)
        settled = not payload.get("scanning", True)
        base_ready = payload.get("ready", False)
        if expected_fresh and settled and base_ready:
            return payload
        time.sleep(0.3)
    raise AssertionError(
        f"timed out waiting for library ready (expect {expect}); last status: {payload}"
    )


def restart_app_and_scan(expect_systems=("nintendo_nes",), timeout: int = 120):
    """Restart the service and wait for the seeded systems' scan to complete.

    Readiness is the typed `/api/core/status` contract reporting each expected
    system 'Fresh' (its ROMs are queryable) — not a grep of the app's log text,
    which silently broke when a log line was renamed. Then let the activity slot
    settle to Idle so background identity hashing doesn't collide with maintenance
    actions a test might trigger.
    """
    exec_cmd("systemctl restart replay-control")
    wait_for_app(timeout)
    wait_for_library_ready(expect_systems, timeout=timeout)
    wait_for_activity_idle(timeout=45)


def library_db_path() -> str:
    """Both hosts can leave a database for the same volume in the fixture."""
    root = "/media/usb/.replay-control-data" if CONTAINER else "/var/lib/replay-control"
    storage_id = exec_cmd("cat /media/usb/.replay-control/storage-id")
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", storage_id):
        pytest.fail("No valid storage identifier for the selected library")
    path = f"{root}/storages/{storage_id}/library.db"
    assert exec_cmd(f"test -f '{path}' && echo ok") == "ok", path
    return path


def reset_library():
    """Wipe the seeded library back to an empty, dismissed-setup state."""
    _require_container()
    exec_checked(
        "set -e; systemctl stop replay-control; "
        f"rm -rf {ROMS_DIR}/* {CAPTURES_DIR}/* {MANUALS_DIR} {MEDIA_DIR}/* "
        f"{STORAGE_ROOT}/.replay-control-data/storages /var/lib/replay-control/storages "
        f"{RC_DIR}/storages {RC_DIR}/user_data.db*; "
        f"mkdir -p {ROMS_DIR} {CAPTURES_DIR} {RECENTS_DIR} {MEDIA_DIR}; "
        f"printf 'analytics = \"false\"\\nsetup_dismissed = \"true\"\\n' > {RC_DIR}/settings.cfg"
    )


def seed_rom(system: str, rom_filename: str, size_mb: int = 1):
    exec_cmd(
        f'mkdir -p "{ROMS_DIR}/{system}"; '
        f'truncate -s {size_mb}M "{ROMS_DIR}/{system}/{rom_filename}"'
    )


def seed_capture(system: str, rom_filename: str, suffix: str = "_20260101_120000") -> str:
    """Drop a 1x1 PNG capture for a ROM. Returns the capture filename."""
    capture_name = f"{rom_filename}{suffix}.png"
    exec_cmd(
        f'mkdir -p "{CAPTURES_DIR}/{system}"; '
        f"printf '%s' '{PNG_1X1_B64}' | base64 -d > \"{CAPTURES_DIR}/{system}/{capture_name}\""
    )
    return capture_name


def seed_recent(system: str, rom_filename: str):
    """Create a .rec recents marker pointing at the seeded ROM."""
    rom_path = f"/roms/{system}/{rom_filename}"
    exec_cmd(
        f'mkdir -p "{RECENTS_DIR}"; '
        f"printf '%s\\n' '{rom_path}' > \"{RECENTS_DIR}/{system}@{rom_filename}.rec\""
    )


def seed_favorite(system: str, rom_filename: str):
    """Create an ungrouped .fav marker (at the favorites root) for a ROM."""
    rom_path = f"/roms/{system}/{rom_filename}"
    exec_cmd(
        f'mkdir -p "{FAVORITES_DIR}"; '
        f"printf '%s' '{rom_path}' > \"{FAVORITES_DIR}/{system}@{rom_filename}.fav\""
    )


def list_files(directory: str) -> list[str]:
    return exec_cmd(f'ls -1 "{directory}" 2>/dev/null || true').splitlines()


def path_exists(path: str) -> bool:
    # exec_cmd already strips its output.
    return exec_cmd(f'test -e "{path}" && echo yes || echo no') == "yes"


def post_sfn(name: str, body: bytes = b"{}", content_type: str = "application/json") -> int:
    """POST a server fn with no session and return the status code.

    Used by the auth-gating tests: an empty body is enough to observe the
    middleware's 200/401/403/404 decision before any arg decoding happens.
    """
    req = Request(
        f"{PI_URL}/sfn/{name}", data=body, method="POST",
        headers={"Content-Type": content_type},
    )
    try:
        return urlopen(req, timeout=10).status
    except HTTPError as exc:
        return exc.code
    except URLError:
        return 0


def http_status(path: str) -> tuple[int, str]:
    """GET a page as a browser would (Accept: text/html) WITHOUT following
    redirects. Returns (status, Location header) so callers can assert on a
    302->/login redirect."""
    req = Request(f"{PI_URL}{path}", headers={"Accept": "text/html"})
    try:
        resp = _NO_REDIRECT_OPENER.open(req, timeout=10)
        return resp.status, resp.headers.get("Location", "")
    except HTTPError as exc:
        # A redirect surfaces here as an HTTPError carrying the Location header.
        return exc.code, exc.headers.get("Location", "")
    except URLError:
        return 0, ""


@pytest.fixture(scope="module")
def modern_library():
    """Provide real indexed rows for Modern journeys in the disposable container."""
    if not CONTAINER:
        yield
        return
    system = "nintendo_nes"
    reset_library()
    for rom in ("Example.nes", "Second.nes"):
        seed_rom(system, rom)
        seed_favorite(system, rom)
    seed_recent(system, "Example.nes")
    restart_app_and_scan([system])
    try:
        yield
    finally:
        reset_library()
        restart_app_and_scan(expect_systems=())


@pytest.fixture()
def seeded_game():
    """Seed a single NES ROM and wait for it to be scanned into the library.

    Yields a dict describing the seeded game so tests can build URLs/selectors.
    Resets the library before and after so tests are independent.
    """
    _require_container()
    system = "nintendo_nes"
    rom_filename = "E2E Seed Game.nes"
    reset_library()
    seed_rom(system, rom_filename)
    restart_app_and_scan()
    yield {
        "system": system,
        "rom_filename": rom_filename,
        "detail_url": f"{PI_URL}/games/{system}/{rom_filename}",
        "rom_path": f"/roms/{system}/{rom_filename}",
    }
    reset_library()
    restart_app_and_scan(expect_systems=())


@pytest.fixture()
def clean_settings():
    """Snapshot settings.cfg and restore it (+ restart so in-memory prefs reload)
    on teardown, so a test that changes a preference doesn't leak into others."""
    _require_container()
    settings = f"{RC_DIR}/settings.cfg"
    backup = f"{settings}.e2ebak"
    exec_cmd(f'cp "{settings}" "{backup}" 2>/dev/null || true')
    yield
    exec_cmd(
        f'if [ -f "{backup}" ]; then mv -f "{backup}" "{settings}"; else rm -f "{settings}"; fi; '
        "systemctl restart replay-control >/dev/null 2>&1 || true"
    )
    wait_for_app(60)


# ── RePlayOS fixture (auth tests) ─────────────────────────────────
#
# The container normally boots standalone. This fixture creates /opt/replay
# before relaunching the app as a RePlayOS host with first setup done
# and a known root password, so the auth guard + login flow can be exercised.
# Shared here so any future RePlayOS host test can reuse it.

# RePlayOS settings live under /etc/replay-control.
REPLAYOS_SETTINGS_DIR = "/etc/replay-control"

# Known device (root) password so login_admin can verify it via /etc/shadow
# (needs python3 + libcrypt1, added to Containerfile.replayos).
ADMIN_PW = "replaytest123"

_REPLAYOS_PIDFILE = "/var/run/replay-control-replayos-e2e.pid"
# nohup + </dev/null + /proc/1/fd redirection keeps the detached instance alive
# after the podman-exec session closes (same trick as mock_systemctl.sh); the
# pidfile lets teardown stop exactly this instance.
_REPLAYOS_LAUNCH = (
    "nohup /usr/local/bin/replay-control-app --dangerous-disable-https "
    "--dangerous-allow-insecure-auth-over-http --port 8080 "
    "--site-root /usr/local/share/replay/site "
    f"</dev/null >/proc/1/fd/1 2>/proc/1/fd/2 & echo $! > {_REPLAYOS_PIDFILE}"
)


def _start_replayos(first_setup_done: bool):
    """Stop standalone and relaunch the app on a RePlayOS host with a known root
    password. `first_setup_done` controls whether the guard enforces role gating
    (True) or shows the first-setup flow (False)."""
    _require_container()
    exec_cmd("systemctl stop replay-control >/dev/null 2>&1 || true")
    time.sleep(1)
    done = "true" if first_setup_done else "false"
    exec_cmd(
        'mkdir -p /opt/replay; touch /opt/replay/launcher; '
        'sed -i "/^system_storage/d" /media/sd/config/replay.cfg 2>/dev/null || true; '
        'printf "system_storage = \\"usb\\"\\n" >> /media/sd/config/replay.cfg; '
        f"mkdir -p {REPLAYOS_SETTINGS_DIR}; "
        f'sed -i "/^first_setup_done/d; /^analytics/d" {REPLAYOS_SETTINGS_DIR}/settings.cfg 2>/dev/null || true; '
        f'printf "analytics = \\"false\\"\\nfirst_setup_done = \\"{done}\\"\\n" >> {REPLAYOS_SETTINGS_DIR}/settings.cfg; '
        f"echo 'root:{ADMIN_PW}' | chpasswd"
    )
    exec_cmd(_REPLAYOS_LAUNCH)
    wait_for_app(timeout=60)


def _stop_replayos():
    """Stop the RePlayOS instance and restore the standalone service."""
    exec_cmd(
        f"[ -f {_REPLAYOS_PIDFILE} ] && kill $(cat {_REPLAYOS_PIDFILE}) 2>/dev/null || true; "
        f"rm -f {_REPLAYOS_PIDFILE} /opt/replay/launcher; rmdir /opt/replay 2>/dev/null || true"
    )
    time.sleep(1)
    exec_cmd("systemctl start replay-control >/dev/null 2>&1 || true")
    wait_for_app(timeout=60)


@contextmanager
def replayos_session(*, first_setup_done):
    _start_replayos(first_setup_done)
    try:
        yield
    finally:
        _stop_replayos()


@pytest.fixture(scope="module")
def replayos_first_setup():
    """RePlayOS host with first-setup PENDING (the /first-setup flow is active)."""
    with replayos_session(first_setup_done=False):
        yield


@pytest.fixture(scope="module")
def connected_replayos():
    if not CONTAINER:
        yield
        return
    reset_library()
    seed_rom("nintendo_nes", "Featured.nes")
    seed_rom("nintendo_gc", "Fixture.iso")
    seed_rom("sony_ps2", "Fixture.iso")
    seed_recent("nintendo_nes", "Featured.nes")
    seed_favorite("nintendo_nes", "Featured.nes")
    exec_checked(f"""
        set -e
        mkdir -p /tmp/net-control/api/v1 /media/usb/saves/nintendo_nes /etc/replay-control
        echo '{{}}' > /tmp/net-control/api/v1/get_status
        echo '{{"version":"RePlayOS v2.2.19"}}' > /tmp/net-control/api/v1/get_version
        echo 'replay_api_token = "123456"' >> /etc/replay-control/settings.cfg
        echo '{{"model":"Raspberry Pi 5","version":"2.2.19","insider_enabled":true}}' > /tmp/net-control/api/v1/get_info
        echo '{{"type":"replay","config":{{"video_engine":"vulkan","video_monitor_x":0,"audio_system_volume":5}}}}' > /tmp/net-control/api/v1/get_config
        cd /media/usb/saves/nintendo_nes
        for slot in 1 2 3 4; do
            touch -d "@$((1700000000 + slot))" "Featured.sst$slot"
            echo '{PNG_1X1_B64}' | base64 -d > "Featured.sst$slot.png"
        done
        nohup python3 -m http.server 55356 -b 127.0.0.1 -d /tmp/net-control </dev/null >/dev/null 2>&1 &
        echo $! > /tmp/net-control.pid
    """)
    try:
        with replayos_session(first_setup_done=True):
            wait_for_library_ready(["nintendo_nes", "nintendo_gc", "sony_ps2"])
            yield
    finally:
        exec_checked("""
            kill "$(cat /tmp/net-control.pid)"
            sed -i '/^replay_api_token/d' /etc/replay-control/settings.cfg
            rm -rf /tmp/net-control /tmp/net-control.pid /media/usb/saves/nintendo_nes/Featured.sst*
        """)


@pytest.fixture(scope="module")
def running_game(connected_replayos):
    if CONTAINER:
        exec_checked("""
            cd /tmp/net-control/api/v1
            echo '{"available":true,"current_number":1,"count":2}' > get_media_status
            echo '{"system":"nintendo_nes","game_file":"/media/usb/roms/nintendo_nes/Featured.nes","game_name":"Featured.nes","view":"game_play","view_id":2,"screen_type":"crt"}' > get_status
        """)
        yield "/games/nintendo_nes/Featured.nes"
    else:
        yield os.getenv("ACTIVE_GAME_DETAIL_PATH")


def open_authenticated(page, path):
    goto_hydrated(page, path, timeout=60000)
    if "/login" in page.url:
        password = page.locator("#login-admin-password")
        password.fill(ADMIN_PW if CONTAINER else os.environ.get("PI_PASS", "replayos"))
        page.locator("form").filter(has=password).locator("button").click()
        page.wait_for_url(f"{PI_URL}{path}", timeout=60000)
        wait_hydrated(page, timeout=60000)
