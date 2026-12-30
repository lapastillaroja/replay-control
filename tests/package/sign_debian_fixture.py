"""Sign a single architecture inside a disposable Debian test container."""

import runpy
import sys
from pathlib import Path

signing = runpy.run_path("/root/sign-packages.py")
run = signing["run"]
key_file = Path("/srv/key.asc")
if not key_file.exists():
    run("gpg", "--batch", "--passphrase", "", "--quick-gen-key", "Test only", "rsa2048", "sign", "1d")
records = run("gpg", "--with-colons", "-K").splitlines()
key = next(line.split(":")[9] for line in records if line.startswith("fpr:"))
key_file.write_text(run("gpg", "--armor", "--export", key) + "\n")

version, channel, arch = sys.argv[1:]
if channel == "beta" and "+" not in version:
    signing["empty_apt"](Path("/srv"), "public", key, (arch,))
else:
    signing["build_apt"](Path("/root"), Path("/srv"), version, "public", key, architectures=(arch,))
signing["empty_apt"](Path("/srv"), "insiders", key, (arch,))
deb = Path(f"/root/replay-control_{version}_{arch}.deb")
manifest = Path("/root/checksums.sha256")
manifest.write_text(f"{signing['digest'](deb)}  {deb.name}\n")
signing["sign"](manifest, key)
