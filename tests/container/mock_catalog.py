"""Build disposable signed update catalogs for the package and browser suites."""

import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path


def _versions():
    manifest = Path(__file__).resolve().parents[2] / "crates/app/Cargo.toml"
    major = int(re.search(r'^version\s*=\s*"(\d+)', manifest.read_text(), re.M)[1]) + 1
    return f"{major}.0.0", f"{major}.1.0-beta.1"


MOCK_STABLE_VERSION, MOCK_BETA_VERSION = _versions()


def release(version, audience="public"):
    return dict(version=version, audience=audience, notes="Modern update fixture",
                published_at="2026-12-31T00:00:00Z")


def signed_fixture(directory, releases):
    directory = Path(directory)
    updates = directory / "updates"
    updates.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as home:
        gpg = ["gpg", "--homedir", home, "--batch", "--passphrase", ""]
        subprocess.run([*gpg, "--quick-gen-key", "Replay Control Test", "rsa2048", "cert", "1d"], check=True)
        records = subprocess.check_output([*gpg, "--with-colons", "-K"], text=True)
        key = next(line.split(":")[9] for line in records.splitlines() if line.startswith("fpr:"))
        subprocess.run([*gpg, "--quick-add-key", key, "rsa2048", "sign", "1d"], check=True)
        (directory / "test.asc").write_bytes(subprocess.check_output([*gpg, "--armor", "--export"]))
        payload = json.dumps(dict(schema=1, releases=releases))
        signature = subprocess.check_output([*gpg, "--armor", "--detach-sign", "--output", "-"],
                                            input=payload.encode()).decode()
        (updates / "releases.json").write_text(json.dumps(dict(payload=payload, signature=signature)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    destination = parser.parse_args().directory
    signed_fixture(destination, [
        release("9.8.2-beta.1", "testers"),
        release("9.8.1-beta.1", "insiders"),
        release("9.8.0", "insiders"),
        release(MOCK_BETA_VERSION),
        release(MOCK_STABLE_VERSION),
    ])
    (destination / "health").write_text("ok")
