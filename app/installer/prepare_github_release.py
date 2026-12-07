"""Sign the built installer and prepare the assets for a GitHub Release."""

import argparse
import base64
import hashlib
import json
import os
import re
import subprocess
import tempfile
from datetime import datetime, timezone
from pathlib import Path


PACKAGE = "nemory-model-server_x64-setup.exe"
RELEASES = "https://github.com/nemory-forge/nemory-model-server/releases/download"


def prepare(folder: Path, version: str) -> None:
    if not re.fullmatch(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", version):
        raise ValueError("Expected a stable version in X.Y.Z format.")
    setup = folder / PACKAGE
    with setup.open("rb") as stream:
        if stream.read(2) != b"MZ":
            raise ValueError("The installer is not a Windows executable.")
        stream.seek(0)
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if (folder / "SHA256SUMS.txt").read_text(encoding="ascii").strip() != f"{digest}  {PACKAGE}":
        raise ValueError("The installer does not match the build checksum.")

    german, english = (
        (folder / f"notes-{version}.{language}.txt").read_text(encoding="utf-8-sig").strip()
        for language in ("de", "en")
    )
    if not german or not english:
        raise ValueError("The release requires German and English notes.")

    secret = os.environ.pop("NMS_UPDATE_PRIVATE_KEY_B64", "").strip()
    public = os.environ.pop("NMS_UPDATE_PUBLIC_KEY", "").strip()
    password = os.environ.pop("NMS_UPDATE_PRIVATE_KEY_PASSWORD", "")
    if not secret or not public:
        raise ValueError("The release environment lacks the signing key or its public verification key.")
    if "\n" in password or "\r" in password:
        raise ValueError("The signing key password must be a single line.")

    with tempfile.TemporaryDirectory(prefix="nms-sign-") as directory:
        private_file = Path(directory) / "update.key"
        public_file = Path(directory) / "update.pub"
        signature_file = Path(directory) / "update.minisig"
        private_file.write_bytes(base64.b64decode(secret, validate=True))
        public_file.write_bytes(base64.b64decode(public, validate=True))
        subprocess.run(
            ["minisign", "-S", "-s", str(private_file), "-m", str(setup),
             "-t", f"version:{version}", "-x", str(signature_file)],
            input=(password + "\n").encode(), check=True, timeout=90,
        )
        subprocess.run(
            ["minisign", "-V", "-p", str(public_file), "-m", str(setup), "-x", str(signature_file)],
            check=True, timeout=90,
        )
        signature_bytes = signature_file.read_bytes()
        if signature_bytes.splitlines()[2] != f"trusted comment: version:{version}".encode():
            raise ValueError("The signature is missing the authenticated release version.")
        signature = base64.b64encode(signature_bytes).decode("ascii")

    (folder / f"{PACKAGE}.sig").write_text(signature + "\n", encoding="ascii")
    manifest = {
        "version": version,
        "pub_date": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "notes": german,
        "notes_en": english,
        "platforms": {"windows-x86_64": {
            "url": f"{RELEASES}/v{version}/{PACKAGE}",
            "signature": signature,
        }},
    }
    (folder / "latest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("version")
    args = parser.parse_args()
    prepare(args.folder, args.version)
