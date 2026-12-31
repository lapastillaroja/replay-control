#!/usr/bin/env python3
"""Publish a verified repository tree to one R2 channel, data before indexes."""

import argparse
import hashlib
import json
import os
import re
import secrets
import subprocess
import tarfile
import tempfile
import time
from http.client import HTTPException
from pathlib import Path
from urllib.request import Request, urlopen

from botocore.exceptions import ClientError

if __package__:
    from .release_catalog import publish_catalog, publish_downloads, release_entry, release_number
    from .sign_packages import signing_key
else:
    from release_catalog import publish_catalog, publish_downloads, release_entry, release_number
    from sign_packages import signing_key

PUBLIC = "https://packages.replaycontrol.com"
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


def beta_files(root):
    paths = {p.relative_to(root).as_posix(): p for p in root.rglob("*") if p.is_file()}
    for name in ("public", "insiders"):
        for arch in ("amd64", "arm64"):
            if paths[f"apt/dists/{name}/main/binary-{arch}/Packages"].stat().st_size:
                raise ValueError("Beta cannot populate a package index")
        if f"apt/dists/{name}/InRelease" not in paths or f"rpm/{name}/x86_64/repodata/repomd.xml.asc" not in paths:
            raise ValueError("Missing signed empty indexes")
    if any(k.endswith((".deb", ".rpm")) or k.startswith("flatpak/") for k in paths):
        raise ValueError("Beta contains installable repository content")
    return paths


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
    other = "public" if channel == "insiders" else "insiders"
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


def container_tags(version, releases, audience):
    current = release_number(version)
    if "-" in version:
        return
    newest = public = current
    for release in releases:
        tag = release["tagName"]
        if "-" in tag:
            continue
        try:
            candidate = release_number(tag.removeprefix("v"))
        except ValueError:
            continue
        newest = max(candidate, newest)
        if not release["isPrerelease"]:
            public = max(candidate, public)
    if audience == "public" and current == public:
        yield "latest"
    if current == newest:
        yield "insiders"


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


def publish(client, bucket, root, version, channel="public"):
    release_number(version)
    if "-" in version:
        paths = beta_files(root)
        active = {}
        for name in ("public", "insiders"):
            seed = {k: v for k, v in paths.items() if k.startswith((f"apt/dists/{name}/", f"rpm/{name}/"))}
            active.update(publish_tree(client, bucket, seed, None, name))
        return active
    if channel not in ("public", "insiders"):
        raise ValueError("Invalid audience")
    paths = files(root, version, channel)

    # Both package managers need signed indexes even before the first stable release.
    other = "public" if channel == "insiders" else "insiders"
    empty = {
        name: paths.pop(name)
        for name in list(paths)
        if name.startswith((f"apt/dists/{other}/", f"rpm/{other}/"))
    }
    active = publish_tree(client, bucket, empty, None, other)

    # A Flatpak installation follows a single remote. Mirror the newest signed tree.
    preview = {
        name.replace("flatpak/public/", "flatpak/insiders/"): path
        for name, path in paths.items()
        if name.startswith(f"flatpak/{channel}/")
    }
    if channel == "insiders":
        for name in preview:
            del paths[name]
    active.update(publish_tree(client, bucket, paths, version, channel))
    active.update(publish_tree(client, bucket, preview, version, "flatpak-insiders"))
    return active


def publish_tree(client, bucket, paths, version, channel):
    history = f"history/{channel}.json"
    previous = read_history(client, bucket, history)
    if previous:
        if version is None:
            return previous[0]["files"]
        latest = previous[0]["version"]
        if latest and release_number(version) < release_number(latest):
            if channel == "flatpak-insiders":
                return previous[0]["files"]
            raise ValueError("Refusing to roll the channel back")
    hashes = {}
    for name, path in paths.items():
        with path.open("rb") as source:
            hashes[name] = hashlib.file_digest(source, "sha256").hexdigest()
    if previous and version == previous[0]["version"]:
        if previous[0]["files"] != hashes:
            raise ValueError("Refusing to replace an existing release")
        print("Release already published")
        return hashes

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
    if channel == "flatpak-insiders":
        channel = "insiders"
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
    return hashes


def public_digest(name):
    url = f"{PUBLIC}/{name}"
    request = Request(url, headers={"User-Agent": "Replay-Control-Release-Verifier/1.0 (+https://replaycontrol.com)"})
    with urlopen(request, timeout=30) as response:
        if response.url != url or response.status != 200:
            raise ValueError(f"Unexpected public response for {name}")
        digest = hashlib.sha256()
        while chunk := response.read(1024 * 1024):
            digest.update(chunk)
        return digest.hexdigest()


def verify_public(active):
    """Check the same URLs package managers see, including cached responses."""
    pending = {
        name for name in active
        if name.startswith(("releases/", "updates/")) or priority(name) >= 3 or name.endswith((
            ".asc", ".deb", ".rpm", "/Packages.gz", "/summary.sig", "/summary.idx.sig"
        ))
    }
    for delay in (0, 5, 15, 30):
        if delay:
            time.sleep(delay)
        for name in sorted(pending):
            try:
                if public_digest(name) == active[name]:
                    pending.remove(name)
            except (OSError, HTTPException):
                continue
        if not pending:
            return
    raise RuntimeError(f"Public repository unavailable or stale at {PUBLIC}: {sorted(pending)}")


def verify_assets(assets, fingerprint, version):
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
    required = {
        "install.sh", "release.json", "repository.sha256", "audience.txt", "replay-control.asc",
        f"replay-control-{version}-1.x86_64.rpm",
        f"replay-control-{version}-x86_64.flatpak",
        *(f"replay-control_{version}_{arch}.deb" for arch in ("arm64", "amd64")),
    }
    if not required <= expected or expected != {p.name for p in assets.iterdir()}:
        raise ValueError("Unexpected release assets")
    subprocess.run(["sha256sum", "-c", "checksums.sha256"], cwd=assets, check=True)
    audience = (assets / "audience.txt").read_text().strip()
    if audience not in ("public", "insiders", "testers"):
        raise ValueError("Unknown audience")
    if audience == "testers" and "-" not in version:
        raise ValueError("Test invitations require a beta")
    if ("promotion.tar" in expected) != (audience == "insiders" and "-" not in version):
        raise ValueError("Unexpected promotion payload")
    return audience


def verify_release(root, fingerprint, version):
    """Authenticate the exact repository tree after the artifact handoff."""
    assets = root.parent / "assets"
    audience = verify_assets(assets, fingerprint, version)
    inventory = (assets / "repository.sha256").resolve()
    subprocess.run(["sha256sum", "--quiet", "-c", inventory], cwd=root, check=True)
    listed = {line[66:] for line in inventory.read_text().splitlines()}
    if listed != {str(p.relative_to(root)) for p in root.rglob("*") if p.is_file()}:
        raise ValueError("Unexpected repository content")
    return audience


def extract_promotion(assets, root, version, fingerprint):
    if "-" in version or verify_assets(assets, fingerprint, version) != "insiders":
        raise ValueError("Only finished Insider releases can be promoted")
    with tarfile.open(assets / "promotion.tar") as archive:
        archive.extractall(root, filter="data")
    public = root / "public"
    paths = files(public, version, "public")
    for name, path in paths.items():
        if name.endswith((".deb", ".rpm")):
            with path.open("rb") as actual, (assets / path.name).open("rb") as expected:
                if hashlib.file_digest(actual, "sha256").digest() != hashlib.file_digest(expected, "sha256").digest():
                    raise ValueError("Promotion package mismatch")
    return public


def check_bucket(client, bucket, *, check_public=False):
    data = secrets.token_bytes(32)
    key = f"readiness/{secrets.token_hex(16)}"
    try:
        client.put_object(Bucket=bucket, Key=key, Body=data, CacheControl="no-store")
        with client.get_object(Bucket=bucket, Key=key)["Body"] as body:
            if body.read() != data:
                raise ValueError("R2 probe failed read-back")
        if check_public:
            if public_digest(key) != hashlib.sha256(data).hexdigest():
                raise ValueError("Public download differs from the R2 probe")
            print(f"Verified temporary download through {PUBLIC}")
    finally:
        client.delete_object(Bucket=bucket, Key=key)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-bucket", action="store_true")
    parser.add_argument("--check-public", action="store_true")
    parser.add_argument("tag", nargs="?")
    parser.add_argument("root", nargs="?", type=Path)
    parser.add_argument("--publish", action="store_true")
    parser.add_argument("--promote", action="store_true")
    args = parser.parse_args()
    if args.check_bucket and not args.tag and not args.publish and not args.promote:
        return check_bucket(r2_client(), os.environ["R2_BUCKET"], check_public=args.check_public)
    if args.check_bucket or args.check_public or not args.root:
        parser.error("Expected TAG ROOT [--publish] or --check-bucket [--check-public]")
    version = args.tag.removeprefix("v")
    release_number(version)
    fingerprint = os.environ["PACKAGE_SIGNING_FINGERPRINT"].upper()
    with tempfile.TemporaryDirectory() as work:
        root = args.root
        if args.promote:
            root = extract_promotion(root, Path(work), version, fingerprint)
            channel = "public"
        else:
            channel = verify_release(root, fingerprint, version)
        paths = beta_files(root) if "-" in version else files(root, version, channel)
        assets = args.root if args.promote else root.parent / "assets"
        entry = release_entry(assets, version, channel)
        if not args.publish:
            print(f"Dry run: {len(paths)} files. No R2 requests.")
            return
        client, bucket = r2_client(), os.environ["R2_BUCKET"]
        with signing_key() as (key, _, _):
            if not args.promote:
                verify_public(publish_downloads(client, bucket, assets, version))
            verify_public(publish(client, bucket, root, version, channel))
            verify_public(publish_catalog(client, bucket, entry, key))


def r2_client():
    import boto3
    from botocore.config import Config

    for setting in ("R2_ENDPOINT", "R2_BUCKET", "R2_ACCESS_KEY_ID", "R2_SECRET_ACCESS_KEY"):
        if not os.environ.get(setting):
            raise ValueError(f"Missing package environment setting {setting}")
    endpoint = os.environ["R2_ENDPOINT"].rstrip("/")
    if not re.fullmatch(r"https://[0-9a-f]{32}\.r2\.cloudflarestorage\.com", endpoint):
        raise ValueError("Expected the Cloudflare R2 account endpoint")
    return boto3.client(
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


if __name__ == "__main__":
    main()
