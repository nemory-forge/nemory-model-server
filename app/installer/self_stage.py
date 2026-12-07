"""Prepare an explicit, experimental payload for the self-written installer.

This only stages files; it does not create a working or distributable installer.
The executable supplied as uninstaller must eventually implement the native
uninstall flow. Callers must verify dependencies and code before releasing it.
"""
from __future__ import annotations

import hashlib
import os
import shutil
from pathlib import Path

from dependency_notices import REPORTS
from self_package import manifest


def regular_file(path: Path) -> Path:
    if path.is_symlink() or getattr(path.lstat(), "st_file_attributes", 0) & 0x400:
        raise ValueError(f"Verknüpfung ist nicht erlaubt: {path}")
    if not path.is_file():
        raise ValueError(f"Datei fehlt: {path}")
    return path.resolve(strict=True)


def prepare_stage(runtime: Path, app: Path, uninstaller: Path,
                  webview: Path, webview_sha256: str, destination: Path, *,
                  dependency_notices: Path, mdns: Path | None = None):
    runtime = runtime.resolve(strict=True)
    files = [entry for entry in manifest(runtime)
             if entry["path"].startswith(("runtime/", "licenses/"))]
    names = {entry["path"].casefold() for entry in files}
    if "runtime/node.exe" not in names:
        raise ValueError("Die mitgelieferte Gateway-Laufzeit ist unvollständig.")
    node_notice = regular_file(runtime / "licenses" / "Node-LICENSE.txt")
    if node_notice.stat().st_size == 0:
        raise ValueError("Der Lizenztext der Node.js-Laufzeit fehlt.")
    reports = [regular_file(dependency_notices / name) for name in REPORTS]
    if any(report.stat().st_size == 0 for report in reports):
        raise ValueError("Die Lizenzhinweise der App-Abhängigkeiten sind unvollständig.")
    license_file = regular_file(Path(__file__).resolve().parents[2] / "LICENSE")
    app, uninstaller, webview = map(regular_file, (app, uninstaller, webview))
    executables = (app, uninstaller, webview)
    if mdns is not None:
        mdns = regular_file(mdns)
        executables += (mdns,)
    for executable in executables:
        with executable.open("rb") as stream:
            if stream.read(2) != b"MZ":
                raise ValueError(f"Keine Windows-Programmdatei: {executable}")
    if len(webview_sha256) != 64 or any(c not in "0123456789abcdef" for c in webview_sha256):
        raise ValueError("WebView2-Prüfsumme ist ungültig.")
    digest = hashlib.sha256()
    with webview.open("rb") as stream:
        for block in iter(lambda: stream.read(4 * 1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != webview_sha256:
        raise ValueError("WebView2-Prüfsumme stimmt nicht.")
    destination = destination.absolute()
    parent = destination.parent.resolve(strict=True)
    destination = parent / destination.name
    for source in (runtime, *executables):
        if destination == source or destination in source.parents or source in destination.parents:
            raise ValueError("Ausgabe darf nicht mit Eingabepfaden überlappen.")
    destination.mkdir()  # Never replace an existing directory.
    try:
        shutil.copy2(app, destination / "app.exe")
        shutil.copy2(uninstaller, destination / "uninstall.exe")
        shutil.copy2(license_file, destination / "LICENSE.txt")
        (destination / "nms-installed.marker").write_text("Nemory Model Server self-installer v1\n", encoding="utf-8")
        bundled = destination / "runtime-payload"
        bundled.mkdir()
        for folder in ("runtime", "licenses"):
            if (runtime / folder).is_dir():
                shutil.copytree(runtime / folder, bundled / folder, symlinks=False)
        (destination / "prerequisites").mkdir()
        shutil.copy2(webview, destination / "prerequisites" / "WebView2Setup.exe")
        # Detect any source change during the potentially long copy.
        if manifest(bundled) != files:
            raise ValueError("Gateway-Laufzeit hat sich beim Kopieren geändert.")
        for report in reports:
            shutil.copy2(report, bundled / "licenses" / report.name)
        if mdns is not None:
            shutil.copy2(mdns, bundled / "runtime" / "nms-mdns.exe")
        staged_webview = destination / "prerequisites" / "WebView2Setup.exe"
        copied = hashlib.sha256()
        with staged_webview.open("rb") as stream:
            for block in iter(lambda: stream.read(4 * 1024 * 1024), b""):
                copied.update(block)
        if copied.hexdigest() != webview_sha256:
            raise ValueError("WebView2 hat sich beim Kopieren geändert.")
        # Re-read every staged byte and reject keys, models, and reparse points.
        return manifest(destination)
    except Exception as error:
        # Leave the explicit staging location for inspection; never recursively
        # delete a directory that another process could have modified.
        raise RuntimeError(f"Paketvorbereitung unvollständig in {destination}: {error}") from error
