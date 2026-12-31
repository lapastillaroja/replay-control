"""Exercise release publication in memory. No Cloudflare credentials required."""

import json
import hashlib
import shutil
import subprocess
from collections import Counter
from io import BytesIO
from pathlib import Path
from unittest.mock import patch

import boto3
import pytest
from moto import mock_aws

from scripts.release_catalog import CATALOG, merge_releases, publish_catalog, publish_downloads, read_catalog
from scripts.publish_packages import PUBLIC, check_bucket, container_tags, publish, verify_public

BUCKET = "replay-control-packages"


@pytest.fixture
def client():
    with mock_aws():
        s3 = boto3.client("s3", region_name="us-east-1")
        s3.create_bucket(Bucket=BUCKET)
        yield s3


def tree(tmp_path, version, channel="public"):
    root = tmp_path / version
    other = "public" if channel == "insiders" else "insiders"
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
        "2.1.1",
        "2.1.2",
        "2.1.3",
        "2.1.10",
    ):
        channel = "public" if version == "2.0.0" else "insiders"
        root = tree(tmp_path, version, channel)
        publish(client, BUCKET, root, version, channel)
    names = keys(client)
    assert "flatpak/public/objects/aa/2.0.0" in names
    assert "flatpak/insiders/objects/aa/shared" in names
    assert not any("2.1.1_" in name for name in names)
    assert "flatpak/insiders/objects/aa/2.1.1" not in names
    assert "flatpak/insiders/objects/aa/2.1.2" in names
    with patch.object(client, "put_object", side_effect=AssertionError):
        publish(client, BUCKET, root, version, channel)
        (root / "apt/dists/insiders/InRelease").write_text("replacement")
        with pytest.raises(ValueError, match="replace"):
            publish(client, BUCKET, root, version, channel)
        with pytest.raises(ValueError, match="roll"):
            publish(client, BUCKET, tmp_path / "2.1.2", "2.1.2", "insiders")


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
        "apt/dists/public/InRelease",
        "rpm/public/x86_64/repodata/repomd.xml",
        "flatpak/public/summary",
    ):
        assert client.get_object(Bucket=BUCKET, Key=name)["Body"].read() == b"2.0.0"
    publish(client, BUCKET, root, "2.0.1")
    history = json.load(
        client.get_object(Bucket=BUCKET, Key="history/public.json")["Body"]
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
    (root / "apt/dists/public/InRelease").unlink()
    with pytest.raises(ValueError, match="Missing"):
        publish(client, BUCKET, root, "2.0.0")
    assert keys(client) == set()


@pytest.mark.parametrize("committed", [False, True])
def test_history_timeout_keeps_indexes_consistent(tmp_path, client, committed):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    root = tree(tmp_path, "2.0.1")
    put = client.put_object

    def timeout(**kwargs):
        if kwargs["Key"] == "history/public.json":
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
        client.get_object(Bucket=BUCKET, Key="history/public.json")["Body"]
    )
    assert history[0]["version"] == expected
    for name in (
        "apt/dists/public/InRelease",
        "rpm/public/x86_64/repodata/repomd.xml",
        "flatpak/public/summary",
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
            "history/public.json",
            "rpm/public/x86_64/repodata/repomd.xml",
        } and isinstance(kwargs["Body"], bytes):
            raise ConnectionError("interrupted")
        return put(**kwargs)

    with patch.object(client, "put_object", side_effect=fail), pytest.raises(
        RuntimeError, match="Incomplete rollback.*repomd"
    ):
        publish(client, BUCKET, tree(tmp_path, "2.0.1"), "2.0.1")
    for name in ("apt/dists/public/InRelease", "flatpak/public/summary"):
        assert client.get_object(Bucket=BUCKET, Key=name)["Body"].read() == b"2.0.0"


def test_ambiguous_history_failure_does_not_revert_committed_indexes(tmp_path, client):
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    put, get = client.put_object, client.get_object
    lost_reply = False

    def timeout(**kwargs):
        nonlocal lost_reply
        result = put(**kwargs)
        if kwargs["Key"] == "history/public.json":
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
        get(Bucket=BUCKET, Key="apt/dists/public/InRelease")["Body"].read() == b"2.0.1"
    )


def test_audiences_and_same_version_promotion(tmp_path, client):
    releases = []
    for version, audience, expected in [
        ("2.0.0", "public", ["latest", "insiders"]),
        ("2.1.0", "insiders", ["insiders"]),
        ("2.0.1", "public", ["latest"]),
        ("2.1.0", "public", ["latest", "insiders"]),
        ("2.1.1", "public", ["latest", "insiders"]),
    ]:
        root = tree(tmp_path / audience, version, audience)
        publish(client, BUCKET, root, version, audience)
        assert list(container_tags(version, releases, audience)) == expected
        releases.append({"tagName": "v" + version, "isPrerelease": audience != "public"})
        for name, alias in [("insiders", "insiders"), ("public", "latest")]:
            if alias in expected:
                assert client.get_object(Bucket=BUCKET, Key=f"flatpak/{name}/summary")["Body"].read().decode() == version
    assert not list(container_tags("2.0.0", releases, "public"))


def test_beta_is_download_only(tmp_path, client):
    root = tmp_path / "beta"
    for name in ("public", "insiders"):
        for suffix in ("amd64", "arm64"):
            path = root / f"apt/dists/{name}/main/binary-{suffix}/Packages"
            path.parent.mkdir(parents=True)
            path.touch()
        (root / f"apt/dists/{name}/InRelease").write_text("empty")
        index = root / f"rpm/{name}/x86_64/repodata/repomd.xml.asc"
        index.parent.mkdir(parents=True)
        index.touch()
    version = "2.0.0-beta.1"
    publish(client, BUCKET, root, version)
    assert not list(container_tags(version, [], "public"))
    publish(client, BUCKET, tree(tmp_path, "2.0.0"), "2.0.0")
    publish(client, BUCKET, root, "2.1.0-beta.1", "testers")
    assert client.get_object(Bucket=BUCKET, Key="apt/dists/public/InRelease")["Body"].read() == b"2.0.0"
    path.write_text("leak")
    with pytest.raises(ValueError, match="Beta"):
        publish(client, BUCKET, root, version)


@pytest.fixture
def signer(tmp_path, monkeypatch):
    home = tmp_path / "gnupg"
    home.mkdir(mode=0o700)
    monkeypatch.setenv("GNUPGHOME", str(home))
    gpg = ["gpg", "--batch", "--passphrase", ""]
    subprocess.run([*gpg, "--quick-gen-key", "Catalog Test", "rsa2048", "cert", "1d"], check=True)
    records = subprocess.check_output([*gpg, "--with-colons", "-K"], text=True)
    key = next(line.split(":")[9] for line in records.splitlines() if line.startswith("fpr:"))
    subprocess.run([*gpg, "--quick-add-key", key, "rsa2048", "sign", "1d"], check=True)
    (tmp_path / "key.asc").write_bytes(subprocess.check_output([*gpg, "--armor", "--export"]))
    return key


def entry(version, audience="public"):
    return dict(version=version, audience=audience, notes="Notes", published_at="2026-12-31")


def test_catalog_retains_stable_releases_across_long_beta_campaigns():
    stable = [entry("2.0.1", "insiders"), entry("2.0.0")]
    releases = stable + [entry(f"2.1.0-beta.{n}") for n in range(1, 110)]
    result = merge_releases(releases, entry("2.1.0-beta.110"))
    assert result[:2] == [entry("2.1.0-beta.110"), entry("2.1.0-beta.109")]
    assert result[-2:] == stable
    assert entry("2.1.0-beta.1") not in result


def test_signed_catalog_and_promotion(client, signer):
    def publish_entry(version, audience):
        publish_catalog(client, BUCKET, entry(version, audience), signer)
        return read_catalog(client, BUCKET, signer)[0]

    assert publish_entry("2.0.0-beta.1", "testers") == []
    assert publish_entry("2.0.0", "insiders") == [entry("2.0.0", "insiders")]
    assert publish_entry("2.0.0", "public") == [entry("2.0.0")]
    assert publish_entry("2.1.0-beta.1", "testers") == [entry("2.0.0")]
    with pytest.raises(ValueError, match="Cannot replace"):
        publish_entry("2.0.0", "insiders")
    data = client.get_object(Bucket=BUCKET, Key=CATALOG)["Body"].read()
    client.put_object(Bucket=BUCKET, Key=CATALOG, Body=data.replace(b"public", b"insiders"))
    with pytest.raises(subprocess.CalledProcessError):
        publish_entry("2.1.0", "public")


def test_downloads_are_immutable_and_retryable(client, tmp_path):
    (tmp_path / "replay-control.asc").write_bytes(b"key")
    payload = tmp_path / "example.deb"
    payload.write_bytes(b"release")
    first = publish_downloads(client, BUCKET, tmp_path, "2.0.0-beta.1")
    assert "releases/2.0.0-beta.1/example.deb" in first
    assert publish_downloads(client, BUCKET, tmp_path, "2.0.0-beta.1") == first
    payload.write_bytes(b"replacement")
    with pytest.raises(ValueError, match="Cannot replace"):
        publish_downloads(client, BUCKET, tmp_path, "2.0.0-beta.1")


@pytest.mark.parametrize(("choice", "latest"), [("beta", "2.1.0-beta.10"), ("latest", "2.0.0")])
def test_installer_verifies_public_discovery(tmp_path, client, signer, choice, latest):
    for release in [entry("2.0.0-beta.2"), entry("2.0.0"), entry("2.1.0-beta.10"),
                    entry("2.1.0-beta.2"), entry("2.2.0", "insiders"), entry("2.3.0-beta.1", "testers")]:
        publish_catalog(client, BUCKET, release, signer)
    fixture = tmp_path / "catalog.json"
    fixture.write_bytes(client.get_object(Bucket=BUCKET, Key=CATALOG)["Body"].read())
    root = Path(__file__).resolve().parents[2]
    script = (root / "install.sh").read_text().removesuffix('main "$@"\n')
    pin = hashlib.sha256((root / "packaging/replay-control.asc").read_bytes()).hexdigest()
    assert pin in script
    key = tmp_path / "key.asc"
    script = script.replace(pin, hashlib.sha256(key.read_bytes()).hexdigest())
    script = script.replace(PUBLIC + "/keys/replay-control.asc", key.as_uri())
    script = script.replace(PUBLIC + "/" + CATALOG, fixture.as_uri()).replace("%{http_code}", "200")
    if not shutil.which("sqv"):
        script += """
sqv() { gpg --batch --verify signature payload; }
"""
    script += """
install_release() { echo "selected $1 $2"; }
MODE=local
VERSION=$1
install_package
"""
    def run(mode):
        return subprocess.run(["bash", "-s", "--", mode], input=script, text=True, capture_output=True)
    result = run(choice)
    assert result.returncode == 0, result.stderr
    assert f"selected {latest} {choice if choice == 'beta' else 'stable'}" in result.stdout
    fixture.write_bytes(fixture.read_bytes().replace(b"insiders", b"public"))
    assert run(choice).returncode != 0
    assert "selected 2.3.0-beta.1 beta" in run("v2.3.0-beta.1").stdout


def test_retry_interrupted_flatpak_promotion(tmp_path, client):
    early = "2.0.0"
    publish(client, BUCKET, tree(tmp_path, early, "insiders"), early, "insiders")
    public = tree(tmp_path, "2.0.1")
    put = client.put_object

    def interrupt(**kwargs):
        if kwargs["Key"] == "flatpak/insiders/summary" and not isinstance(kwargs["Body"], bytes):
            raise ConnectionError("interrupted promotion")
        return put(**kwargs)

    with patch.object(client, "put_object", side_effect=interrupt), pytest.raises(ConnectionError):
        publish(client, BUCKET, public, "2.0.1")
    for suffix in ("summary", "summary.sig"):
        key = f"flatpak/insiders/{suffix}"
        assert client.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode() == early
    publish(client, BUCKET, public, "2.0.1")
    assert client.get_object(Bucket=BUCKET, Key="flatpak/insiders/summary")["Body"].read() == b"2.0.1"


def test_public_check_uses_active_channels_and_retries_only_stale_urls(tmp_path, client):
    for version in ("2.0.0", "2.1.0", "2.0.1"):
        channel = "insiders" if version == "2.1.0" else "public"
        root = tree(tmp_path, version, channel)
        active = publish(client, BUCKET, root, version, channel)
    calls = Counter()

    def download(request, timeout):
        assert request.get_header("User-agent").startswith("Replay-Control-Release-Verifier/")
        url = request.full_url
        assert url.startswith(PUBLIC + "/")
        name = url.removeprefix(PUBLIC + "/")
        calls[name] += 1
        if name == "flatpak/insiders/summary" and calls[name] == 1:
            raise TimeoutError()
        data = client.get_object(Bucket=BUCKET, Key=name)["Body"].read()
        if name == "apt/dists/public/InRelease" and calls[name] == 1:
            data = b"stale"
        response = BytesIO(data)
        response.url, response.status = url, 200
        return response

    with patch("scripts.publish_packages.urlopen", download), patch("scripts.publish_packages.time.sleep"):
        verify_public(active)
        assert calls["flatpak/insiders/summary"] == calls["apt/dists/public/InRelease"] == 2
        for name in ("keys/replay-control.asc", "replay-control-insiders.flatpakrepo",
                     "rpm/insiders/x86_64/repodata/repomd.xml.asc", "flatpak/public/summary.sig",
                     "apt/pool/public/arm64/replay-control_2.0.1_arm64.deb",
                     "rpm/public/x86_64/replay-control-2.0.1-1.x86_64.rpm"):
            assert calls[name] == 1
        with patch.object(client, "put_object", side_effect=AssertionError):
            verify_public(publish(client, BUCKET, root, version))


def test_broken_public_endpoint_blocks_release():
    with patch("scripts.publish_packages.urlopen", side_effect=ConnectionError), patch(
        "scripts.publish_packages.time.sleep"
    ), pytest.raises(RuntimeError, match="keys/replay-control.asc"):
        verify_public({"keys/replay-control.asc": "missing"})


@pytest.mark.parametrize("stale", [False, True])
def test_public_probe_verifies_the_temporary_object_and_cleans_up(client, stale):
    def download(request, timeout):
        assert request.get_header("User-agent").startswith("Replay-Control-Release-Verifier/")
        url = request.full_url
        assert url.startswith(PUBLIC + "/readiness/")
        key = url.removeprefix(PUBLIC + "/")
        data = client.get_object(Bucket=BUCKET, Key=key)["Body"].read()
        response = BytesIO(b"stale" if stale else data)
        response.url, response.status = url, 200
        return response

    with patch("scripts.publish_packages.urlopen", side_effect=download) as fetch:
        if stale:
            with pytest.raises(ValueError, match="Public download differs"):
                check_bucket(client, BUCKET, check_public=True)
        else:
            check_bucket(client, BUCKET, check_public=True)
        fetch.assert_called_once()
    assert not keys(client)


def test_bucket_rehearsal_cleans_up_on_failed_read(client):
    client.put_object(Bucket=BUCKET, Key="keep", Body=b"previous")
    check_bucket(client, BUCKET)
    assert keys(client) == {"keep"}
    with patch.object(client, "get_object", side_effect=TimeoutError), pytest.raises(TimeoutError):
        check_bucket(client, BUCKET)
    assert keys(client) == {"keep"}


@pytest.mark.parametrize(("tag", "choice", "valid"), [
    ("v2.0.0", None, False),
    ("v2.0.0", "public", True),
    ("v2.0.0", "insiders", True),
    ("v2.0.0", "testers", False),
    ("v2.0.0-beta.1", "testers", True),
    ("v2.0.0-beta.1", "unknown", False),
])
def test_release_audience_is_bound_to_tag(tmp_path, tag, choice, valid):
    script = Path(__file__).resolve().parents[2] / "scripts/release-audience.sh"
    (tmp_path / "src").mkdir()
    (tmp_path / "src/lib.rs").touch()
    manifest = f'[package]\nname = "replay-control-app"\nversion = "{tag[1:]}"\n'
    if choice is not None:
        manifest += f'[package.metadata.release]\naudience = "{choice}"\n'
    (tmp_path / "Cargo.toml").write_text(manifest)
    result = subprocess.run([script, tag], cwd=tmp_path, capture_output=True, text=True)
    assert (result.returncode == 0) == valid
    if valid:
        assert result.stdout.strip() == choice
    assert subprocess.run([script, "v2.9.0"], cwd=tmp_path).returncode != 0
