"""Start the shipped Compose stack with a local image and disposable library."""

import json
import os
import sys
from uuid import uuid4

from support import ROOT, command, eventually


def smoke(image):
    engine = os.environ.get("CONTAINER_ENGINE", "docker")
    compose = (
        [os.environ["COMPOSE_BIN"]]
        if "COMPOSE_BIN" in os.environ
        else [engine, "compose"]
    )
    project = f"rc-compose-{uuid4().hex[:10]}"
    roms = f"{project}-roms"
    data = f"{project}_replay-data"
    helper = "docker.io/library/python:3.12-slim"
    config = ROOT / "packaging/docker/compose.yaml"

    def seed(*args):
        return command(
            engine,
            "run",
            "--network",
            "none",
            "--rm",
            "-v",
            f"{roms}:/roms",
            "-v",
            f"{data}:/data",
            helper,
            *args,
        ).stdout

    def stack(*args):
        return command(
            *compose,
            "-p",
            project,
            "-f",
            config,
            "-f",
            "-",
            *args,
            input=json.dumps(override),
            env=env,
        ).stdout.strip()

    def check():
        container = stack("ps", "-q", "replay-control")
        info = json.loads(command(engine, "inspect", container).stdout)[0]
        ports = info["NetworkSettings"]["Ports"]
        binding = ports["8443/tcp"][0]
        assert binding["HostIp"] == "127.0.0.1"
        assert not ports.get("8080/tcp")
        port = int(binding["HostPort"])
        assert port > 0 and port != 8443
        url = f"https://127.0.0.1:{port}"

        def scanned():
            if engine == "podman":
                # Probe the published port on the remote engine's loopback.
                page = command(
                    engine,
                    "run",
                    "--rm",
                    "--network",
                    "host",
                    helper,
                    "python",
                    "-c",
                    """
import ssl, sys, urllib.request
with urllib.request.urlopen(sys.argv[1], context=ssl._create_unverified_context(), timeout=5) as response:
    print(response.read().decode())
""",
                    url,
                ).stdout
            else:
                page = command("curl", "-kfSs", "--max-time", "10", url + "/").stdout
            return "Sample.md" in page and 'data-container="true"' in page

        eventually(scanned, "Compose HTTPS and ROM scan", timeout=90)
        return seed("cat", "/data/storage/.replay-control/storage-id").strip()

    command(engine, "volume", "create", roms)
    path = command(
        engine, "volume", "inspect", "--format", "{{.Mountpoint}}", roms
    ).stdout.strip()
    env = dict(os.environ, ROM_DIR=path, HTTPS_PORT="0")
    override = {
        "services": {
            "replay-control": {
                "image": image,
                "environment": {"REPLAY_CONTROL_SKIP_FIRST_RUN_SEED": "1"},
            }
        }
    }
    try:
        stack("create", "--pull", "never")
        # Podman copies the image's /data permissions on first start. A root
        # fixture container must never initialize that volume first.
        stack(
            "run",
            "--rm",
            "--no-deps",
            "--entrypoint",
            "/app/replay-control-app",
            "replay-control",
            "--help",
        )
        seed(
            "sh",
            "-ec",
            """mkdir -p /roms/sega_smd
            echo sample >/roms/sega_smd/Sample.md""",
        )
        command(
            engine,
            "run",
            "--rm",
            "--network",
            "none",
            "--user",
            "1000:1000",
            "-v",
            f"{data}:/data",
            helper,
            "sh",
            "-ec",
            """mkdir -p /data/config
            echo 'analytics = "false"' >/data/config/settings.cfg""",
        )
        stack("start")
        identity = check()
        stack("up", "-d", "--force-recreate", "--pull", "never")
        assert identity and check() == identity
        print("Compose startup, custom HTTPS binding, ROM scan and recreation passed")
    finally:
        stack("down", "-v")
        command(engine, "volume", "rm", roms)


if __name__ == "__main__":
    smoke(sys.argv[1])
