"""Exercise the shipped image without sharing host paths or contacting external services."""

import json
import os
import re
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4

from support import command, eventually


def smoke(image):
    engine = os.environ.get("CONTAINER_ENGINE", "docker")
    name = f"rc-smoke-{uuid4().hex[:10]}"
    data, roms = f"{name}-data", f"{name}-roms"

    def run(*args, **kwargs):
        return command(engine, *args, **kwargs)

    probe = f"{name}-probe"
    metadata = json.loads(run("image", "inspect", image).stdout)[0]
    platform = f"linux/{metadata['Architecture']}"
    print(f"Testing {platform} image ({metadata['Size']} bytes)")

    def execute(*args):
        return run("exec", probe, *args).stdout.strip()

    def request(path, body=None):
        return execute(
            "python",
            "-c",
            """
import ssl, sys, urllib.request, urllib.error
data = sys.argv[2].encode() if len(sys.argv) == 3 else None
request = urllib.request.Request("https://127.0.0.1:8443" + sys.argv[1], data,
                                 {"Accept": "application/x-www-form-urlencoded"})
context = ssl.create_default_context(cafile="/data/db/tls/replay-control-self-signed.crt")
try:
    response = urllib.request.urlopen(request, context=context, timeout=15)
except urllib.error.HTTPError as error:
    response = error
print(response.read().decode())
""",
            path,
            *([body] if body is not None else []),
        )

    def post(action, body):
        route = command(
            sys.executable,
            Path(__file__).with_name("extract-server-function-route.py"),
            wasm,
            f"/sfn/{action}",
        ).stdout.strip()
        return request(route, body)

    def start():
        run(
            "run",
            "--platform",
            platform,
            "-d",
            "--name",
            name,
            "--network",
            f"container:{probe}",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--tmpfs",
            "/tmp",
            "--tmpfs",
            "/var/tmp",
            "-e",
            "REPLAY_CONTROL_SKIP_FIRST_RUN_SEED=1",
            "-v",
            f"{data}:/data",
            "-v",
            f"{roms}:/data/storage/roms:ro",
            image,
        )
        info = json.loads(run("inspect", name).stdout)[0]
        assert info["Config"]["User"] == "1000:1000"
        assert info["HostConfig"]["ReadonlyRootfs"]
        assert not next(
            m["RW"] for m in info["Mounts"] if m["Destination"] == "/data/storage/roms"
        )
        health = info["Config"]["Healthcheck"]["Test"]
        assert health[:3] == ["CMD", "/app/replay-control-app", "--healthcheck"]
        eventually(
            lambda: run("exec", name, *health[1:]).returncode == 0,
            "native HTTPS check",
            timeout=90,
        )
        untrusted = run(
            "exec",
            name,
            *health[1:-1],
            "/etc/ssl/certs/ca-certificates.crt",
            check=False,
        )
        assert (
            untrusted.returncode != 0
            and "HTTPS health check failed" in untrusted.stderr
        )
        assert json.loads(request("/api/version"))["version"]
        return execute("cat", "/data/storage/.replay-control/storage-id")

    try:
        for volume in (data, roms):
            run("volume", "create", volume)
        missing = run(
            "run",
            "--platform",
            platform,
            "--network",
            "none",
            "--rm",
            "-v",
            f"{data}:/data",
            image,
            check=False,
        )
        assert (
            missing.returncode != 0
            and "Mount your ROM directory" in missing.stdout + missing.stderr
        )
        # Keep test utilities outside the scratch image. Both containers share
        # only an isolated loopback network and the disposable volumes.
        run(
            "run",
            "-d",
            "--name",
            probe,
            "--network",
            "none",
            "-v",
            f"{data}:/data",
            "-v",
            f"{roms}:/roms",
            "docker.io/library/python:3.12-slim",
            "sleep",
            "infinity",
        )
        execute(
            "sh",
            "-ec",
            """
            mkdir -p /roms/sega_smd
            echo sample >/roms/sega_smd/Sample.md
        """,
        )
        run(
            "exec",
            "--user",
            "1000:1000",
            probe,
            "sh",
            "-ec",
            """
            mkdir -p /data/config
            echo 'analytics = "false"' >/data/config/settings.cfg
        """,
        )
        identity = start()
        eventually(lambda: "Sample.md" in request("/"), "ROM scan", timeout=90)
        page = request("/")
        assert 'data-container="true"' in page
        key = re.search(r'id="library-key" content="([^"]+)"', page)[1]
        with TemporaryDirectory() as directory:
            run("cp", f"{name}:/app/site/pkg", directory)
            wasm = next(Path(directory).rglob("replay_control_app.*.wasm"))
            stats = json.loads(post("get_live_stats", ""))
            assert 0 < stats["disk_total_bytes"]
            assert (
                stats["disk_used_bytes"] + stats["disk_available_bytes"]
                <= stats["disk_total_bytes"]
            )
            result = post(
                "add_favorite",
                f"library_key={key}&system=sega_smd&rom_path=Sample.md&grouped=false",
            )
            assert json.loads(result)["rom_filename"] == "Sample.md", result
            assert "recreate the container" in post("start_update", "tag=v2.0.1")
        run("stop", "--time", "10", name)
        assert json.loads(run("inspect", name).stdout)[0]["State"]["ExitCode"] == 0
        run("rm", name)
        assert start() == identity
        assert (
            execute("cat", "/data/storage/library/favorites/sega_smd@Sample.md.fav")
            == "Sample.md"
        )
        assert execute("cat", "/roms/sega_smd/Sample.md") == "sample"
        assert 'analytics = "false"' in execute("cat", "/data/config/settings.cfg")
        execute("test", "-s", f"/data/db/storages/{identity}/library.db")
        execute("test", "-s", "/data/storage/.replay-control/user_data.db")
        print(
            f"Passed container startup, ROM scan, favourites, update guard and recreation: {image}"
        )
    except Exception:
        logs = run("logs", name, check=False)
        print((logs.stdout + logs.stderr)[-2500:], file=sys.stderr)
        raise
    finally:
        run("rm", "-f", name, check=False)
        run("rm", "-f", probe, check=False)
        run("volume", "rm", data, roms, check=False)


if __name__ == "__main__":
    smoke(sys.argv[1])
