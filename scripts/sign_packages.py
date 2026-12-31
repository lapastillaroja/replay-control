#!/usr/bin/env python3
"""Sign a release and build a standalone repository tree. No network access."""

import argparse
import base64
import gzip
import hashlib
import json
from datetime import datetime, timezone
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
from contextlib import contextmanager
from pathlib import Path

APP = "io.github.lapastillaroja.ReplayControl"
BASE = "https://packages.replaycontrol.com"


def run(*args, cwd=None, data=None):
    return subprocess.check_output(args, cwd=cwd, input=data).decode().strip()


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def import_key(fingerprint, work):
    secret = os.environ.pop("PACKAGE_SIGNING_SUBKEY", "")
    if not re.fullmatch("[A-F0-9]{40}", fingerprint) or not secret:
        raise ValueError("Expected primary fingerprint and base64 signing subkey")
    run("gpg", "--batch", "--import", data=base64.b64decode(secret, validate=True))
    records = [
        line.split(":") for line in run("gpg", "--with-colons", "-K").splitlines()
    ]
    primary = [r for r in records if r[0] == "sec"]
    if (
        len(primary) != 1
        or primary[0][14] != "#"
        or next(r[9] for r in records if r[0] == "fpr") != fingerprint
    ):
        raise ValueError("Expected only a signing subkey of the pinned primary key")
    available = [r for r in records if r[0] == "ssb" and r[14] == "+"]
    if (
        len(available) != 1
        or "s" not in available[0][11]
        or available[0][1] in ("e", "r")
    ):
        raise ValueError("Expected one active signing subkey")
    public = subprocess.check_output(["gpg", "--export", fingerprint])
    (work / "pubring.gpg").write_bytes(public)
    return public


def sign(path, fingerprint, inline=False):
    output = path.with_name("InRelease" if inline else path.name + ".asc")
    run(
        "gpg",
        "--batch",
        "--armor",
        "--local-user",
        fingerprint,
        "--output",
        output,
        "--clearsign" if inline else "--detach-sign",
        path,
    )
    status = run(
        "gpg",
        "--batch",
        "--status-fd=1",
        "--verify",
        output,
        *([] if inline else [path]),
    )
    if not any(
        line.startswith("[GNUPG:] VALIDSIG ") and line.endswith(fingerprint)
        for line in status.splitlines()
    ):
        raise ValueError(f"Invalid signature on {path.name}")


def validate_deb(deb, version, arch):
    for field, expected in (
        ("Architecture", arch),
        ("Package", "replay-control"),
        ("Version", version.replace("-", "~")),
    ):
        if run("dpkg-deb", "-f", deb, field) != expected:
            raise ValueError(f"Unexpected {field} in {deb.name}")


def build_apt(assets, repo, version, channel, key, *, architectures=("arm64", "amd64")):
    root = repo / "apt"
    suite = root / "dists" / channel
    for arch in architectures:
        deb = assets / f"replay-control_{version}_{arch}.deb"
        validate_deb(deb, version, arch)
        pool = root / "pool" / channel / arch
        pool.mkdir(parents=True)
        shutil.copyfile(deb, pool / deb.name)
        index = suite / "main" / f"binary-{arch}"
        index.mkdir(parents=True)
        packages = run("apt-ftparchive", "packages", pool.relative_to(root), cwd=root)
        if f"SHA256: {digest(deb)}" not in packages:
            raise ValueError(f"Missing digest for {deb.name}")
        content = (packages + "\n\n").encode()
        (index / "Packages").write_bytes(content)
        (index / "Packages.gz").write_bytes(gzip.compress(content, mtime=0))
    sign_suite(suite, channel, key, architectures)


def empty_apt(repo, channel, key, architectures=("arm64", "amd64")):
    suite = repo / "apt/dists" / channel
    for arch in architectures:
        index = suite / "main" / f"binary-{arch}"
        index.mkdir(parents=True)
        (index / "Packages").touch()
        (index / "Packages.gz").write_bytes(gzip.compress(b"", mtime=0))
    sign_suite(suite, channel, key, architectures)


def sign_suite(suite, channel, key, architectures):
    release = suite / "Release"
    fields = {
        "Origin": "Replay Control",
        "Suite": channel,
        "Codename": channel,
        "Architectures": " ".join(sorted(architectures)),
        "Components": "main",
        "Acquire-By-Hash": "yes",
    }
    options = [
        arg
        for name, value in fields.items()
        for arg in ("-o", f"APT::FTPArchive::Release::{name}={value}")
    ]
    release.write_text(
        run("apt-ftparchive", *options, "release", ".", cwd=suite) + "\n"
    )
    for path in list(suite.glob("main/binary-*/Packages*")):
        for algorithm in ("sha256", "sha512"):
            with path.open("rb") as source:
                hashed = (
                    path.parent
                    / "by-hash"
                    / algorithm.upper()
                    / hashlib.file_digest(source, algorithm).hexdigest()
                )
            hashed.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, hashed)
    sign(release, key, inline=True)
    sign(release, key)
    (suite / "Release.asc").rename(suite / "Release.gpg")


def sign_rpm(assets, repo, version, key, work):
    rpm = assets / f"replay-control-{version}-1.x86_64.rpm"
    db = ("--dbpath", str(work / "rpmdb"))
    run("rpmkeys", *db, "--import", repo / "keys/replay-control.asc")
    identity = run(
        "rpm", *db, "-qp", "--qf", "%{NAME}|%{VERSION}|%{RELEASE}|%{ARCH}", rpm
    )
    if identity != f"replay-control|{version.replace('-', '~')}|1|x86_64":
        raise ValueError("Unexpected RPM identity")
    run(
        "rpmsign",
        *db,
        "--define",
        "__gpg /usr/bin/gpg",
        "--define",
        f"_gpg_name {key}",
        "--addsign",
        rpm,
    )
    if not re.search(r"Signature.*: OK", run("rpmkeys", *db, "-Kv", rpm)):
        raise ValueError("Unsigned RPM")


def build_rpm(assets, repo, version, channel, key):
    rpm = assets / f"replay-control-{version}-1.x86_64.rpm"
    root = repo / "rpm" / channel / "x86_64"
    root.mkdir(parents=True)
    shutil.copyfile(rpm, root / rpm.name)
    index_rpm(root, key)


def rpm_source(channel):
    sections = ["# Managed by Replay Control"]
    for name in ("public", "insiders"):
        enabled = int(name == "public" or channel == "insiders")
        sections.append(
            f"[replay-control-{name}]\nname=Replay Control {name}\n"
            f"baseurl={BASE}/rpm/{name}/$basearch/\nenabled={enabled}\n"
            "gpgcheck=1\nrepo_gpgcheck=1\ngpgkey=file:///etc/pki/rpm-gpg/replay-control.asc"
        )
    return "\n".join(sections)


def index_rpm(root, key):
    run("createrepo_c", "--checksum", "sha256", root)
    sign(root / "repodata/repomd.xml", key)


def build_flatpak(assets, repo, version, channel, key, public, work):
    bundle = assets / f"replay-control-{version}-x86_64.flatpak"
    root = repo / "flatpak" / channel
    root.mkdir(parents=True)
    run("ostree", "init", "--mode=archive-z2", f"--repo={root}")
    run(
        "flatpak",
        "build-import-bundle",
        "--no-update-summary",
        f"--gpg-sign={key}",
        root,
        bundle,
    )
    ref = f"app/{APP}/x86_64/master"
    if run("ostree", "refs", f"--repo={root}") != ref:
        raise ValueError("Unexpected Flatpak ID, architecture or branch")
    run("flatpak", "build-update-repo", f"--gpg-sign={key}", root)
    run("ostree", "fsck", f"--repo={root}")
    for branch in run("ostree", "refs", f"--repo={root}").splitlines():
        info = run("ostree", "show", f"--repo={root}", f"--gpg-homedir={work}", branch)
        if "Good signature" not in info:
            raise ValueError(f"Missing signature for {branch}")
    # A fresh client verifies the signed summary against just the exported key.
    os.environ["FLATPAK_USER_DIR"] = str(work / "client")
    run(
        "flatpak",
        "--user",
        "remote-add",
        f"--gpg-import={work}/pubring.gpg",
        "verify",
        root.as_uri(),
    )
    if APP not in run(
        "flatpak", "--user", "remote-ls", "verify", "--columns=application"
    ):
        raise ValueError("Flatpak summary verification failed")
    run(
        "flatpak",
        "build-bundle",
        f"--gpg-keys={work}/pubring.gpg",
        "--runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo",
        root,
        work / bundle.name,
        APP,
    )
    shutil.copyfile(work / bundle.name, bundle)
    (root / ".lock").unlink(missing_ok=True)
    for directory in ("tmp", "state"):
        shutil.rmtree(root / directory, ignore_errors=True)
    return base64.b64encode(public).decode()


@contextmanager
def signing_key():
    key = os.environ["PACKAGE_SIGNING_FINGERPRINT"].upper()
    os.environ["LC_ALL"] = "C"
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        home = work / "gnupg"
        home.mkdir(mode=0o700)
        os.environ["GNUPGHOME"] = str(home)
        public = import_key(key, work)
        yield key, public, work


def check_key(certificate):
    with signing_key() as (key, _, work):
        if (run("gpg", "--armor", "--export", key) + "\n").encode() != certificate.read_bytes():
            raise ValueError("Signing key does not match the approved public certificate")
        challenge = work / "signing-test"
        challenge.write_bytes(os.urandom(32))
        sign(challenge, key)


def empty_indexes(repo, channel, key):
    empty_apt(repo, channel, key)
    empty = repo / "rpm" / channel / "x86_64"
    empty.mkdir(parents=True)
    index_rpm(empty, key)


def build_channel(assets, repo, version, channel, key, encoded):
    build_apt(assets, repo, version, channel, key)
    build_rpm(assets, repo, version, channel, key)
    empty_indexes(repo, "public" if channel == "insiders" else "insiders", key)
    suites = "public insiders" if channel == "insiders" else "public"
    for ext, body in {
        "sources": f"# Managed by Replay Control\nTypes: deb\nURIs: {BASE}/apt\nSuites: {suites}\nComponents: main\nSigned-By: /etc/apt/keyrings/replay-control.asc",
        "repo": rpm_source(channel),
        "flatpakrepo": f"[Flatpak Repo]\nTitle=Replay Control {channel}\nUrl={BASE}/flatpak/{channel}/\nGPGKey={encoded}",
    }.items():
        (repo / f"replay-control-{channel}.{ext}").write_text(body + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--audience", choices=("public", "insiders", "testers"), default="public")
    parser.add_argument("--check-key", type=Path)
    parser.add_argument("tag", nargs="?")
    parser.add_argument("assets", nargs="?", type=Path)
    parser.add_argument("repo", nargs="?", type=Path)
    args = parser.parse_args()
    if args.check_key and not args.tag:
        return check_key(args.check_key)
    if args.check_key or not args.repo:
        parser.error("Expected TAG ASSETS REPO or --check-key CERTIFICATE")
    if not re.fullmatch(r"v2\.\d+\.\d+(-beta\.\d+)?", args.tag):
        parser.error("Expected an RC2 stable or beta tag")
    version = args.tag[1:]
    if args.audience == "testers" and "-" not in version:
        parser.error("Invitations require a beta tag")
    channel = args.audience
    assets, repo = args.assets.resolve(), args.repo.resolve()
    expected = {
        "install.sh",
        f"replay-control-{version}-1.x86_64.rpm",
        f"replay-control-{version}-x86_64.flatpak",
        *(f"replay-control_{version}_{arch}.deb" for arch in ("arm64", "amd64")),
    }
    if repo.exists() or {p.name for p in assets.iterdir()} != expected:
        parser.error("Expected a clean output path and exactly the release inputs")
    if any(p.is_symlink() or not p.is_file() for p in assets.iterdir()):
        parser.error("Release assets must be regular files")
    changelog = Path("CHANGELOG.md").read_text()
    heading = f"## [{version}]"
    if heading not in changelog.splitlines():
        parser.error(f"Missing changelog section for {version}")
    notes = changelog.split(heading, 1)[1].split("\n## [", 1)[0].strip()
    if not notes:
        parser.error("Missing release notes")
    with signing_key() as (key, public, work):
        (repo / "keys").mkdir(parents=True)
        pub = repo / "keys/replay-control.asc"
        pub.write_text(run("gpg", "--armor", "--export", key) + "\n")
        sign_rpm(assets, repo, version, key, work)
        encoded = build_flatpak(assets, repo, version, channel, key, public, work)
        if "-" in version:
            for arch in ("arm64", "amd64"):
                validate_deb(assets / f"replay-control_{version}_{arch}.deb", version, arch)
            # The signed bundle is an explicit download. Only seed empty indexes.
            shutil.rmtree(repo / "flatpak")
            for name in ("public", "insiders"):
                empty_indexes(repo, name, key)
        else:
            build_channel(assets, repo, version, channel, key, encoded)
            if channel == "insiders":
                promotion = work / "public"
                shutil.copytree(repo / "keys", promotion / "keys")
                shutil.copytree(repo / "flatpak/insiders", promotion / "flatpak/public")
                build_channel(assets, promotion, version, "public", key, encoded)
                with tarfile.open(assets / "promotion.tar", "w") as archive:
                    archive.add(promotion, arcname="public")
        (assets / "audience.txt").write_text(args.audience + "\n")
        shutil.copyfile(pub, assets / pub.name)
        (assets / "release.json").write_text(json.dumps({
            "version": version,
            "audience": channel,
            "published_at": datetime.now(timezone.utc).isoformat(),
            "notes": notes,
        }))
        inventory = assets / "repository.sha256"
        inventory.write_text(
            "".join(
                f"{digest(p)}  {p.relative_to(repo)}\n"
                for p in sorted(repo.rglob("*"))
                if p.is_file()
            )
        )
        files = sorted(assets.iterdir())
        manifest = assets / "checksums.sha256"
        manifest.write_text("".join(f"{digest(p)}  {p.name}\n" for p in files))
        sign(manifest, key)


if __name__ == "__main__":
    main()
