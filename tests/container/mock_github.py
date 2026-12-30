#!/usr/bin/env python3
"""
Mock GitHub API server for auto-update testing.

Serves fake GitHub release API responses for the browser update checks.
The app discovers this server via REPLAY_GITHUB_API_URL env var.

Usage:
    python3 tests/container/mock_github.py --port 9999
"""

import argparse
import json
import re
from http.server import HTTPServer, BaseHTTPRequestHandler
from pathlib import Path

REPO = "lapastillaroja/replay-control"


def _read_cargo_version() -> str:
    """Read the app version from Cargo.toml."""
    cargo_toml = Path(__file__).resolve().parents[2] / "crates" / "app" / "Cargo.toml"
    match = re.search(r'^version\s*=\s*"([^"]+)"', cargo_toml.read_text(), re.MULTILINE)
    return match.group(1) if match else "0.1.0"


def _derive_mock_versions(version: str) -> tuple[str, str]:
    """Exercise updates across a major boundary on both channels."""
    major = int(version.split(".")[0]) + 1
    return f"{major}.0.0", f"{major}.1.0-beta.1"


MOCK_STABLE_VERSION, MOCK_BETA_VERSION = _derive_mock_versions(_read_cargo_version())


def release_json(tag: str, prerelease: bool = False) -> dict:
    """Build a GitHub-style release JSON object."""
    return {
        "tag_name": tag,
        "name": f"v{tag}",
        "html_url": f"https://github.com/{REPO}/releases/tag/v{tag}",
        "body": "Modern update fixture",
        "assets": [],
        "prerelease": prerelease,
        "draft": False,
    }


class MockGitHubHandler(BaseHTTPRequestHandler):
    """Serve release metadata."""

    def do_GET(self):

        # Health check
        if self.path == "/health":
            self._json_response({"status": "ok"})
            return

        # Latest release (GitHub only returns non-prerelease here)
        if self.path == f"/repos/{REPO}/releases/latest":
            self._json_response(release_json(MOCK_STABLE_VERSION, prerelease=False))
            return

        # All releases (strip query params for matching)
        path_no_query = self.path.split("?")[0]
        if path_no_query == f"/repos/{REPO}/releases":
            self._json_response([
                dict(release_json("9.8.2-beta.1", True), name="[Testers] invited"),
                dict(release_json("9.8.1-beta.1", True), name="[Insiders] preview"),
                dict(release_json("9.8.0", True), name="[Insiders] early access"),
                release_json(MOCK_BETA_VERSION, prerelease=True),
                release_json(MOCK_STABLE_VERSION, prerelease=False),
            ])
            return

        # Release by tag
        prefix = f"/repos/{REPO}/releases/tags/"
        if self.path.startswith(prefix):
            tag = self.path[len(prefix):]
            self._json_response(release_json(tag))
            return

        self.send_error(404, f"Not found: {self.path}")

    def _json_response(self, data):
        body = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        """Suppress default request logging for cleaner output."""
        pass


def main():
    parser = argparse.ArgumentParser(description="Mock GitHub API server")
    parser.add_argument("--port", type=int, default=9999)
    args = parser.parse_args()

    server = HTTPServer(("0.0.0.0", args.port), MockGitHubHandler)
    print(f"Mock GitHub server listening on port {args.port}")
    print(f"  Stable release: v{MOCK_STABLE_VERSION}")
    print(f"  Beta release:   v{MOCK_BETA_VERSION}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    server.server_close()


if __name__ == "__main__":
    main()
