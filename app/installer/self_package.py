"""Build a manifest for the experimental native installer.

Only a clean staged runtime and explicit application files may enter the package.
This script can write an experimental data bundle. It does not create a Setup.exe.
"""
import argparse
import hashlib
import json
import os
import struct
from pathlib import Path


def manifest(root: Path):
    root = root.resolve(strict=True)
    entries = []
    seen = set()
    for directory, dirnames, filenames in os.walk(root, followlinks=False):
        base = Path(directory)
        for name in dirnames + filenames:
            path = base / name
            # Junctions are reparse points even when is_symlink() is false.
            if path.is_symlink() or getattr(path.lstat(), "st_file_attributes", 0) & 0x400:
                raise ValueError(f"Verknüpfung im Paket: {path}")
        for name in sorted(filenames):
            path = base / name
            relative = path.relative_to(root).as_posix()
            key = relative.casefold()
            if key in seen:
                raise ValueError(f"Doppelter Paketpfad: {relative}")
            seen.add(key)
            if path.suffix.lower() in {".gguf", ".pem", ".pfx", ".key"}:
                raise ValueError(f"Nutzerdatei oder Geheimnis im Paket: {relative}")
            digest = hashlib.sha256()
            with path.open("rb") as handle:
                for block in iter(lambda: handle.read(4 * 1024 * 1024), b""):
                    digest.update(block)
            entries.append({"path": relative, "size": path.stat().st_size, "sha256": digest.hexdigest()})
    return sorted(entries, key=lambda entry: entry["path"].casefold())


def build_bundle(root: Path, output: Path):
    """Write an owned, exclusive output; abort if a source changes while copying."""
    root = root.resolve(strict=True)
    output = output.resolve()
    if output == root or root in output.parents:
        raise ValueError("Das Paket darf nicht im Quellordner liegen.")
    entries = manifest(root)
    if not entries:
        raise ValueError("Paket enthält keine Dateien.")
    document = json.dumps({"schema": 1, "files": entries}, ensure_ascii=False,
                          separators=(",", ":")).encode("utf-8")
    if len(document) > 4 * 1024 * 1024:
        raise ValueError("Paketmanifest ist zu groß.")
    created = False
    try:
        with output.open("xb") as target:
            created = True
            target.write(b"NMSPKG1\0")
            target.write(struct.pack("<Q", len(document)))
            target.write(document)
            for entry in entries:
                digest = hashlib.sha256()
                size = 0
                with (root / entry["path"]).open("rb") as source:
                    for block in iter(lambda: source.read(4 * 1024 * 1024), b""):
                        digest.update(block)
                        size += len(block)
                        target.write(block)
                if size != entry["size"] or digest.hexdigest() != entry["sha256"]:
                    raise ValueError(f"Quelldatei hat sich geändert: {entry['path']}")
    except Exception:
        if created:
            output.unlink(missing_ok=True)
        raise
    return entries


def join_stub_and_bundle(stub: Path, bundle: Path, output: Path):
    """Create an experimental self-contained artifact; no executable is shipped yet."""
    stub = stub.resolve(strict=True)
    bundle = bundle.resolve(strict=True)
    output = output.resolve()
    if output in (stub, bundle):
        raise ValueError("Ausgabedatei darf die Eingaben nicht ersetzen.")
    created = False
    try:
        with output.open("xb") as target:
            created = True
            with stub.open("rb") as source:
                if source.read(2) != b"MZ":
                    raise ValueError("Setup-Starter ist keine Windows-Programmdatei.")
                source.seek(0)
                for block in iter(lambda: source.read(4 * 1024 * 1024), b""):
                    target.write(block)
            offset = target.tell()
            if offset < 64:
                raise ValueError("Setup-Starter ist unvollständig.")
            digest = hashlib.sha256()
            with bundle.open("rb") as source:
                if source.read(8) != b"NMSPKG1\0":
                    raise ValueError("Unbekanntes Paketformat.")
                source.seek(0)
                for block in iter(lambda: source.read(4 * 1024 * 1024), b""):
                    digest.update(block)
                    target.write(block)
            size = target.tell() - offset
            target.write(b"NMSSET01")
            target.write(struct.pack("<QQ", offset, size))
            target.write(digest.digest())
    except Exception:
        if created:
            output.unlink(missing_ok=True)
        raise


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("payload", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--bundle", action="store_true", help="experimentelles Datenpaket statt JSON-Liste erzeugen")
    args = parser.parse_args()
    if args.bundle:
        entries = build_bundle(args.payload, args.output)
        print(f"Experimentelles Datenpaket erstellt: {len(entries)} Dateien")
        return
    entries = manifest(args.payload)
    if not entries:
        raise SystemExit("Paket enthält keine Dateien.")
    # Exclusive creation prevents silently replacing an existing artifact.
    with args.output.open("x", encoding="utf-8", newline="\n") as handle:
        json.dump({"schema": 1, "files": entries}, handle, ensure_ascii=False, indent=2)
        handle.write("\n")


if __name__ == "__main__":
    main()
