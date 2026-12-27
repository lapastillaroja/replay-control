#!/usr/bin/env python3
"""Publish a verified repository tree to one R2 channel, data before indexes."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

from botocore.exceptions import ClientError

RETAIN = 3


def priority(name):
    if name.endswith(("/InRelease", "/repomd.xml", "/summary.idx", "/summary")):
        return 3
    if (
        name.endswith(
            (
                "/Release",
                "/Release.gpg",
                "/repomd.xml.asc",
                "/summary.idx.sig",
                "/summary.sig",
                "/Packages",
                "/Packages.gz",
            )
        )
        or "/refs/" in name
    ):
        return 2
    if name.endswith((".sources", ".repo", ".flatpakrepo")):
        return 4
    return 1


def files(root, version, channel):
    required = {
        "keys/replay-control.asc",
        f"apt/dists/{channel}/InRelease",
        f"rpm/{channel}/x86_64/repodata/repomd.xml",
        f"rpm/{channel}/x86_64/repodata/repomd.xml.asc",
        f"rpm/{channel}/x86_64/replay-control-{version}-1.x86_64.rpm",
        f"flatpak/{channel}/summary",
        f"flatpak/{channel}/summary.sig",
        *(
            f"replay-control-{channel}.{ext}"
            for ext in ("sources", "repo", "flatpakrepo")
        ),
    }
    for arch in ("arm64", "amd64"):
        required.add(f"apt/pool/{channel}/{arch}/replay-control_{version}_{arch}.deb")
        required.add(f"apt/dists/{channel}/main/binary-{arch}/Packages.gz")
    other = "stable" if channel == "beta" else "beta"
    required.update({
        f"apt/dists/{other}/InRelease",
        f"rpm/{other}/x86_64/repodata/repomd.xml",
        f"rpm/{other}/x86_64/repodata/repomd.xml.asc",
        *(f"apt/dists/{other}/main/binary-{arch}/Packages.gz" for arch in ("arm64", "amd64")),
    })
    paths = {}
    for path in root.rglob("*"):
        if path.is_symlink():
            raise ValueError(f"Unexpected symlink: {path}")
        if not path.is_file() or path.name == ".lock":
            continue
        name = path.relative_to(root).as_posix()
        if name not in required and not name.startswith(
            (
                f"apt/dists/{other}/",
                f"rpm/{other}/x86_64/repodata/",
                f"apt/dists/{channel}/",
                f"rpm/{channel}/x86_64/repodata/",
                f"flatpak/{channel}/",
            )
        ):
            raise ValueError(f"Unexpected file: {name}")
        paths[name] = path
    if missing := required - paths.keys():
        raise ValueError(f"Missing repository files: {sorted(missing)}")
    return paths


def release_number(version):
    match = re.fullmatch(r"2\.(\d+)\.(\d+)(?:-beta\.(\d+))?", version)
    if not match:
        raise ValueError("Expected an RC2 release version")
    minor, patch, beta = match.groups()
    return int(minor), int(patch), beta is None, int(beta or 0)


def container_tags(version, tags):
    current = release_number(version)
    newest = stable = current
    for tag in tags:
        try:
            candidate = release_number(tag.removeprefix("v"))
        except ValueError:
            continue
        newest = max(candidate, newest)
        if "-" not in tag:
            stable = max(candidate, stable)
    if "-" not in version and current == stable:
        yield "latest"
    if current == newest:
        yield "beta"


def read_history(client, bucket, history):
    try:
        response = client.get_object(Bucket=bucket, Key=history)
    except ClientError as error:
        if error.response["Error"]["Code"] != "NoSuchKey":
            raise
        return []
    with response["Body"] as body:
        return json.load(body)


class UnknownPublicationState(RuntimeError):
    """Do not restore old indexes while the active release is unknown."""


def write_history(client, bucket, history, previous, keep):
    try:
        client.put_object(
            Bucket=bucket,
            Key=history,
            Body=json.dumps(keep).encode(),
            CacheControl="no-store",
            ContentType="application/json",
        )
    except Exception:
        # A timeout can arrive after the server has committed the write.
        try:
            current = read_history(client, bucket, history)
        except Exception as error:
            raise UnknownPublicationState(
                "Check remote history before retrying"
            ) from error
        if current == previous:
            raise
        if current != keep:
            raise UnknownPublicationState("Publication history changed unexpectedly")


def publish(client, bucket, root, version):
    release_number(version)
    channel = "beta" if "-" in version else "stable"
    paths = files(root, version, channel)

    # Both package managers need signed indexes even before the first stable release.
    other = "stable" if channel == "beta" else "beta"
    empty = {
        name: paths.pop(name)
        for name in list(paths)
        if name.startswith((f"apt/dists/{other}/", f"rpm/{other}/"))
    }
    publish_tree(client, bucket, empty, None, other)

    # A Flatpak installation follows a single remote. Mirror the newest signed tree.
    preview = {
        name.replace("flatpak/stable/", "flatpak/beta/"): path
        for name, path in paths.items()
        if name.startswith(f"flatpak/{channel}/")
    }
    if channel == "beta":
        for name in preview:
            del paths[name]
    publish_tree(client, bucket, paths, version, channel)
    publish_tree(client, bucket, preview, version, "flatpak-beta")


def publish_tree(client, bucket, paths, version, channel):
    history = f"history/{channel}.json"
    previous = read_history(client, bucket, history)
    if previous:
        if version is None:
            return
        latest = previous[0]["version"]
        if latest and release_number(version) < release_number(latest):
            if channel == "flatpak-beta":
                return
            raise ValueError("Refusing to roll the channel back")
    hashes = {}
    for name, path in paths.items():
        with path.open("rb") as source:
            hashes[name] = hashlib.file_digest(source, "sha256").hexdigest()
    if previous and version == previous[0]["version"]:
        if previous[0]["files"] != hashes:
            raise ValueError("Refusing to replace an existing release")
        print("Release already published")
        return

    releases = [{"version": version, "files": hashes}, *previous]
    keep = releases[:RETAIN]
    active = previous[0]["files"] if previous else {}
    restore = {}
    try:
        for name in sorted(paths, key=lambda k: (priority(k), k)):
            if active.get(name) == hashes[name]:
                continue
            if name in active:
                # Only indexes, signatures and setup files should change in place.
                if name.endswith((".deb", ".rpm", ".filez")):
                    raise ValueError(f"Refusing to replace a package object: {name}")
                old = client.get_object(Bucket=bucket, Key=name)["Body"].read()
                if hashlib.sha256(old).hexdigest() != active[name]:
                    raise ValueError(f"Remote object has changed: {name}")
                restore[name] = old
            elif priority(name) > 1:
                restore[name] = None
            with paths[name].open("rb") as source:
                client.put_object(
                    Bucket=bucket, Key=name, Body=source, CacheControl="no-cache"
                )
            body = client.get_object(Bucket=bucket, Key=name)["Body"]
            with body:
                uploaded = hashlib.sha256()
                for chunk in body.iter_chunks(chunk_size=1024 * 1024):
                    uploaded.update(chunk)
                if uploaded.hexdigest() != hashes[name]:
                    raise ValueError(f"Upload verification failed: {name}")
        write_history(client, bucket, history, previous, keep)
    except UnknownPublicationState:
        raise
    except Exception as failure:
        errors = []
        for name, content in reversed(restore.items()):
            try:
                if content is None:
                    client.delete_object(Bucket=bucket, Key=name)
                else:
                    client.put_object(
                        Bucket=bucket, Key=name, Body=content, CacheControl="no-cache"
                    )
            except Exception as error:
                errors.append(f"{name}: {error}")
        if errors:
            raise RuntimeError("Incomplete rollback: " + ", ".join(errors)) from failure
        raise
    if channel == "flatpak-beta":
        channel = "beta"
    retained = {key for entry in keep for key in entry["files"]}
    for entry in releases[RETAIN:]:
        for key in entry["files"].keys() - retained:
            if key.startswith(
                (
                    f"apt/pool/{channel}/",
                    f"apt/dists/{channel}/",
                    f"rpm/{channel}/",
                    f"flatpak/{channel}/",
                )
            ):
                client.delete_object(Bucket=bucket, Key=key)


def verify_release(root, fingerprint):
    """Authenticate the exact repository tree after the artifact handoff."""
    assets = root.parent / "assets"
    with tempfile.TemporaryDirectory() as home:
        gpg = ["gpg", "--homedir", home, "--batch"]
        subprocess.run([*gpg, "--import", assets / "replay-control.asc"], check=True)
        status = subprocess.check_output(
            [
                *gpg,
                "--status-fd=1",
                "--verify",
                assets / "checksums.sha256.asc",
                assets / "checksums.sha256",
            ],
            text=True,
        )
        if not re.fullmatch("[A-F0-9]{40}", fingerprint) or not any(
            line.startswith("[GNUPG:] VALIDSIG ") and line.endswith(fingerprint)
            for line in status.splitlines()
        ):
            raise ValueError(
                "Manifest signer does not match the configured fingerprint"
            )
    manifest = (assets / "checksums.sha256").read_text().splitlines()
    expected = {line[66:] for line in manifest} | {
        "checksums.sha256",
        "checksums.sha256.asc",
    }
    if "repository.sha256" not in expected or expected != {
        p.name for p in assets.iterdir()
    }:
        raise ValueError("Unexpected release assets")
    subprocess.run(["sha256sum", "-c", "checksums.sha256"], cwd=assets, check=True)
    inventory = (assets / "repository.sha256").resolve()
    subprocess.run(["sha256sum", "--quiet", "-c", inventory], cwd=root, check=True)
    listed = {line[66:] for line in inventory.read_text().splitlines()}
    if listed != {str(p.relative_to(root)) for p in root.rglob("*") if p.is_file()}:
        raise ValueError("Unexpected repository content")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("root", type=Path)
    parser.add_argument("--publish", action="store_true")
    args = parser.parse_args()
    version = args.tag.removeprefix("v")
    release_number(version)
    verify_release(args.root, os.environ["PACKAGE_SIGNING_FINGERPRINT"].upper())
    if not args.publish:
        paths = files(args.root, version, "beta" if "-" in version else "stable")
        print(f"Dry run: {len(paths)} files. No R2 requests.")
        return
    import boto3
    from botocore.config import Config

    endpoint = os.environ["R2_ENDPOINT"].rstrip("/")
    if not re.fullmatch(r"https://[0-9a-f]{32}\.r2\.cloudflarestorage\.com", endpoint):
        parser.error("Expected the Cloudflare R2 account endpoint")
    client = boto3.client(
        "s3",
        endpoint_url=endpoint,
        region_name="auto",
        aws_access_key_id=os.environ["R2_ACCESS_KEY_ID"],
        aws_secret_access_key=os.environ["R2_SECRET_ACCESS_KEY"],
        config=Config(
            request_checksum_calculation="when_required",
            response_checksum_validation="when_required",
        ),
    )
    publish(client, os.environ["R2_BUCKET"], args.root, version)


if __name__ == "__main__":
    main()
