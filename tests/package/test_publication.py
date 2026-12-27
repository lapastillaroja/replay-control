"""Exercise release publication in memory. No Cloudflare credentials required."""

import json
import subprocess
from pathlib import Path
from unittest.mock import patch

import boto3
import pytest
from moto import mock_aws

from scripts.publish_packages import container_tags, publish

BUCKET = "replay-control-packages"


@pytest.fixture
def client():
    with mock_aws():
        s3 = boto3.client("s3", region_name="us-east-1")
        s3.create_bucket(Bucket=BUCKET)
        yield s3


def tree(tmp_path, version):
    channel = "beta" if "-" in version else "stable"
    root = tmp_path / version
    other = "stable" if channel == "beta" else "beta"
    paths = [
        f"apt/dists/{other}/InRelease",
        f"rpm/{other}/x86_64/repodata/repomd.xml",
        f"rpm/{other}/x86_64/repodata/repomd.xml.asc",
        *(f"apt/dists/{other}/main/binary-{arch}/Packages.gz" for arch in ("arm64", "amd64")),
        "keys/replay-control.asc",
        f"apt/dists/{channel}/InRelease",
        f"rpm/{channel}/x86_64/repodata/repomd.xml",
        f"rpm/{channel}/x86_64/repodata/repomd.xml.asc",
        f"rpm/{channel}/x86_64/replay-control-{version}-1.x86_64.rpm",
        f"flatpak/{channel}/summary",
        f"flatpak/{channel}/summary.sig",
        f"flatpak/{channel}/objects/aa/shared",
        f"flatpak/{channel}/objects/aa/{version}",
        *(
            f"replay-control-{channel}.{ext}"
            for ext in ("sources", "repo", "flatpakrepo")
        ),
    ]
    for arch in ("arm64", "amd64"):
        paths.append(f"apt/pool/{channel}/{arch}/replay-control_{version}_{arch}.deb")
        paths.append(f"apt/dists/{channel}/main/binary-{arch}/Packages.gz")
    for name in paths:
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("constant" if name.endswith(("shared", ".asc")) else version)
    return root


def keys(client):
    return {o["Key"] for o in client.list_objects_v2(Bucket=BUCKET).get("Contents", [])}


def test_channels_retention_and_immutable_versions(tmp_path, client):
    for version in (
        "2.0.0",
        "2.1.0-beta.1",
        "2.1.0-beta.2",
        "2.1.0-beta.3",
        "2.1.0-beta.10",
    ):
        root = tree(tmp_path, version)
        publish(client, BUCKET, root, version)
    names = keys(client)
    assert "flatpak/stable/objects/aa/2.0.0" in names
    assert "flatpak/beta/objects/aa/shared" in names
    assert not any("2.1.0-beta.1_" in name for name in names)
    assert "flatpak/beta/objects/aa/2.1.0-beta.1" not in names
    assert "flatpak/beta/objects/aa/2.1.0-beta.2" in names
    with patch.object(client, "put_object", side_effect=AssertionError):
        publish(client, BUCKET, root, version)
        (root / "apt/dists/beta/InRelease").write_text("replacement")
        with pytest.raises(ValueError, match="replace"):
            publish(client, BUCKET, root, version)
        with pytest.raises(ValueError, match="roll"):
            publish(client, BUCKET, tmp_path / "2.1.0-beta.2", "2.1.0-beta.2")


def test_failed_payload_verification_leaves_old_indexes(tmp_path, client):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    put = client.put_object

    def corrupt(**kwargs):
        if kwargs["Key"].endswith(".rpm"):
            kwargs["Body"] = b"truncated"
        return put(**kwargs)

    root = tree(tmp_path, "2.0.1")
    with (
        patch.object(client, "put_object", side_effect=corrupt),
        pytest.raises(ValueError, match="verification failed"),
    ):
        publish(client, BUCKET, root, "2.0.1")
    for name in (
        "apt/dists/stable/InRelease",
        "rpm/stable/x86_64/repodata/repomd.xml",
        "flatpak/stable/summary",
    ):
        assert client.get_object(Bucket=BUCKET, Key=name)["Body"].read() == b"2.0.0"
    publish(client, BUCKET, root, "2.0.1")
    history = json.load(
        client.get_object(Bucket=BUCKET, Key="history/stable.json")["Body"]
    )
    assert [entry["version"] for entry in history] == ["2.0.1", "2.0.0"]


def test_index_failure_restores_previous_signed_indexes(tmp_path, client):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    old = {
        key: client.get_object(Bucket=BUCKET, Key=key)["Body"].read()
        for key in keys(client)
    }
    put = client.put_object

    def fail_once(**kwargs):
        if kwargs["Key"].endswith("/repomd.xml") and not isinstance(
            kwargs["Body"], bytes
        ):
            raise ConnectionError("interrupted")
        return put(**kwargs)

    with (
        patch.object(client, "put_object", side_effect=fail_once),
        pytest.raises(ConnectionError),
    ):
        publish(client, BUCKET, tree(tmp_path, "2.0.1"), "2.0.1")
    for name, content in old.items():
        assert client.get_object(Bucket=BUCKET, Key=name)["Body"].read() == content


def test_incomplete_or_foreign_artifacts_fail_before_upload(tmp_path, client):
    root = tree(tmp_path, "2.0.0")
    (root / "foreign").touch()
    with pytest.raises(ValueError, match="Unexpected"):
        publish(client, BUCKET, root, "2.0.0")
    (root / "foreign").unlink()
    (root / "apt/dists/stable/InRelease").unlink()
    with pytest.raises(ValueError, match="Missing"):
        publish(client, BUCKET, root, "2.0.0")
    assert keys(client) == set()


@pytest.mark.parametrize("committed", [False, True])
def test_history_timeout_keeps_indexes_consistent(tmp_path, client, committed):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    root = tree(tmp_path, "2.0.1")
    put = client.put_object

    def timeout(**kwargs):
        if kwargs["Key"] == "history/stable.json":
            if committed:
                put(**kwargs)
            raise TimeoutError("lost acknowledgement")
        return put(**kwargs)

    with patch.object(client, "put_object", side_effect=timeout):
        if committed:
            publish(client, BUCKET, root, "2.0.1")
        else:
            with pytest.raises(TimeoutError):
                publish(client, BUCKET, root, "2.0.1")
    expected = "2.0.1" if committed else "2.0.0"
    history = json.load(
        client.get_object(Bucket=BUCKET, Key="history/stable.json")["Body"]
    )
    assert history[0]["version"] == expected
    for name in (
        "apt/dists/stable/InRelease",
        "rpm/stable/x86_64/repodata/repomd.xml",
        "flatpak/stable/summary",
    ):
        assert (
            client.get_object(Bucket=BUCKET, Key=name)["Body"].read()
            == expected.encode()
        )
    publish(client, BUCKET, root, "2.0.1")


def test_rollback_attempts_every_index_after_a_restore_error(tmp_path, client):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    put = client.put_object

    def fail(**kwargs):
        if kwargs["Key"] in {
            "history/stable.json",
            "rpm/stable/x86_64/repodata/repomd.xml",
        } and isinstance(kwargs["Body"], bytes):
            raise ConnectionError("interrupted")
        return put(**kwargs)

    with patch.object(client, "put_object", side_effect=fail), pytest.raises(
        RuntimeError, match="Incomplete rollback.*repomd"
    ):
        publish(client, BUCKET, tree(tmp_path, "2.0.1"), "2.0.1")
    for name in ("apt/dists/stable/InRelease", "flatpak/stable/summary"):
        assert client.get_object(Bucket=BUCKET, Key=name)["Body"].read() == b"2.0.0"


def test_ambiguous_history_failure_does_not_revert_committed_indexes(tmp_path, client):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    put, get = client.put_object, client.get_object
    lost_reply = False

    def timeout(**kwargs):
        nonlocal lost_reply
        result = put(**kwargs)
        if kwargs["Key"] == "history/stable.json":
            lost_reply = True
            raise TimeoutError()
        return result

    def unavailable(**kwargs):
        if lost_reply:
            raise ConnectionError()
        return get(**kwargs)

    with patch.object(client, "put_object", side_effect=timeout), patch.object(
        client, "get_object", side_effect=unavailable
    ), pytest.raises(RuntimeError, match="Check remote history"):
        publish(client, BUCKET, tree(tmp_path, "2.0.1"), "2.0.1")
    assert (
        get(Bucket=BUCKET, Key="apt/dists/stable/InRelease")["Body"].read() == b"2.0.1"
    )


def test_beta_tracks_stable_without_rolling_back(tmp_path, client):
    def content(key):
        return client.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode()

    tags = []
    for version, expected in (
        ("2.0.0-beta.1", ["beta"]),
        ("2.0.0", ["latest", "beta"]),
        ("2.1.0-beta.1", ["beta"]),
        ("2.0.1", ["latest"]),
    ):
        tags.append("v" + version)
        assert list(container_tags(version, tags)) == expected
        publish(client, BUCKET, tree(tmp_path, version), version)
        if "beta" in expected:
            assert content("flatpak/beta/summary") == version
        if "latest" in expected:
            assert content("flatpak/stable/summary") == version
    assert content("flatpak/beta/summary") == "2.1.0-beta.1"
    assert content("apt/dists/beta/InRelease") == "2.1.0-beta.1"
    assert content("rpm/stable/x86_64/repodata/repomd.xml") == "2.0.1"
    assert not list(container_tags("2.0.0", tags))


@pytest.mark.parametrize("latest", ["v2.0.0", "v2.1.0-beta.10"])
def test_beta_installer_selects_newest_release(latest):
    installer = (Path(__file__).resolve().parents[2] / "install.sh").read_text()
    script = installer.removesuffix('main "$@"\n') + """
fixture=$1
curl() { printf '%s' "$fixture"; }
install_release() { echo "selected $1 $2"; }
MODE=local
VERSION=beta
install_package
"""
    tags = ["v1.3.2", "v2.0.0-beta.2", "v2.0.0-beta.10", latest]
    if "beta" in latest:
        tags += ["v2.1.0-beta.2", "v2.0.0"]
    releases = json.dumps([{"tag_name": tag} for tag in tags])
    result = subprocess.run(["bash", "-s", "--", releases], input=script, check=True, text=True, capture_output=True)
    assert f"selected {latest[1:]} beta" in result.stdout


def test_retry_interrupted_flatpak_promotion(tmp_path, client):
    beta = "2.0.0-beta.1"
    publish(client, BUCKET, tree(tmp_path, beta), beta)
    stable = tree(tmp_path, "2.0.0")
    put = client.put_object

    def interrupt(**kwargs):
        if kwargs["Key"] == "flatpak/beta/summary" and not isinstance(kwargs["Body"], bytes):
            raise ConnectionError("interrupted promotion")
        return put(**kwargs)

    with patch.object(client, "put_object", side_effect=interrupt), pytest.raises(ConnectionError):
        publish(client, BUCKET, stable, "2.0.0")
    for suffix in ("summary", "summary.sig"):
        key = f"flatpak/beta/{suffix}"
        assert client.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode() == beta
    publish(client, BUCKET, stable, "2.0.0")
    assert client.get_object(Bucket=BUCKET, Key="flatpak/beta/summary")["Body"].read() == b"2.0.0"
