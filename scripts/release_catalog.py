"""Signed update catalog and immutable downloads on packages.replaycontrol.com."""

import hashlib
import json
import re
import subprocess
import tempfile
from pathlib import Path

from botocore.exceptions import ClientError

CATALOG = "updates/releases.json"
MAX_BYTES = 4 * 1024 * 1024


def sign_catalog(releases, key):
    payload = json.dumps({"schema": 1, "releases": releases}, separators=(",", ":"))
    signature = subprocess.check_output(
        ["gpg", "--batch", "--local-user", key, "--armor", "--detach-sign", "--output", "-"],
        input=payload.encode(),
    )
    data = json.dumps({"payload": payload, "signature": signature.decode()}).encode()
    if len(data) > MAX_BYTES:
        raise ValueError("Release catalog too large")
    return data


def read_catalog(client, bucket, key):
    try:
        response = client.get_object(Bucket=bucket, Key=CATALOG)
    except ClientError as error:
        if error.response["Error"]["Code"] != "NoSuchKey":
            raise
        return [], None
    with response["Body"] as body:
        envelope = json.loads(body.read(MAX_BYTES + 1))
    with tempfile.TemporaryDirectory() as directory:
        signature = Path(directory) / "catalog.asc"
        signature.write_text(envelope["signature"])
        status = subprocess.check_output(
            ["gpg", "--batch", "--status-fd=1", "--verify", signature, "-"],
            input=envelope["payload"].encode(),
        ).decode()
        if not any(line.startswith("[GNUPG:] VALIDSIG ") and line.endswith(key)
                   for line in status.splitlines()):
            raise ValueError("Unexpected catalog signer")
    catalog = json.loads(envelope["payload"])
    if catalog["schema"] != 1:
        raise ValueError("Unsupported catalog schema")
    return catalog["releases"], response["ETag"]


def release_number(version):
    match = re.fullmatch(r"2\.(\d+)\.(\d+)(?:-beta\.(\d+))?", version)
    if not match:
        raise ValueError("Expected an RC2 release version")
    minor, patch, beta = match.groups()
    return int(minor), int(patch), beta is None, int(beta or 0)


def merge_releases(previous, entry):
    version = entry["version"]
    old = next((item for item in previous if item["version"] == version), None)
    if old and old != entry:
        if old["audience"] != "insiders" or entry != dict(old, audience="public") or "-" in version:
            raise ValueError("Cannot replace a catalog entry")
    if entry["audience"] == "testers":
        return previous
    if entry["audience"] not in ("public", "insiders"):
        raise ValueError("Unknown release audience")
    releases = [entry, *(item for item in previous if item["version"] != version)]
    releases.sort(key=lambda item: release_number(item["version"]), reverse=True)
    # A long beta campaign must never evict the latest stable update.
    latest = {}
    for item in releases:
        latest.setdefault((item["audience"], "-" in item["version"]), item)
    return [item for index, item in enumerate(releases) if index < 100 or item in latest.values()]


def publish_catalog(client, bucket, entry, key):
    previous, etag = read_catalog(client, bucket, key)
    releases = merge_releases(previous, entry)
    if etag and previous == releases:
        with client.get_object(Bucket=bucket, Key=CATALOG, IfMatch=etag)["Body"] as body:
            data = body.read()
    else:
        data = sign_catalog(releases, key)
        client.put_object(
            Bucket=bucket, Key=CATALOG, Body=data, ContentType="application/json",
            CacheControl="no-store", **({"IfMatch": etag} if etag else {"IfNoneMatch": "*"}),
        )
    return {CATALOG: hashlib.sha256(data).hexdigest()}


def release_entry(assets, version, channel):
    entry = json.loads((assets / "release.json").read_text())
    if entry["version"] != version or entry["audience"] != (assets / "audience.txt").read_text().strip():
        raise ValueError("Release metadata does not match signed assets")
    return dict(entry, audience=channel)


def publish_downloads(client, bucket, assets, version):
    hashes = {}
    for path in sorted(assets.iterdir()):
        if path.name == "promotion.tar":
            continue
        name = f"releases/{version}/{path.name}"
        with path.open("rb") as source:
            digest = hashlib.file_digest(source, "sha256").hexdigest()
        try:
            with path.open("rb") as source:
                client.put_object(Bucket=bucket, Key=name, Body=source, IfNoneMatch="*",
                                  CacheControl="no-cache")
        except ClientError as error:
            if error.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise
        body = client.get_object(Bucket=bucket, Key=name)["Body"]
        with body:
            remote = hashlib.sha256()
            for chunk in body.iter_chunks(chunk_size=1024 * 1024):
                remote.update(chunk)
            if remote.hexdigest() != digest:
                raise ValueError(f"Cannot replace release download {name}")
        hashes[name] = digest
    key = (assets / "replay-control.asc").read_bytes()
    client.put_object(Bucket=bucket, Key="keys/replay-control.asc", Body=key, CacheControl="no-cache")
    hashes["keys/replay-control.asc"] = hashlib.sha256(key).hexdigest()
    return hashes
