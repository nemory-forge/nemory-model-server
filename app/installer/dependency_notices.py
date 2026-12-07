"""Generate notices from the exact npm and Cargo dependency versions used to build NMS."""

import argparse
import json
import subprocess
from pathlib import Path

INSTALLER = Path(__file__).resolve().parent
APP = INSTALLER.parent
RUST_APP = "Rust-App-Licenses.html"
RUST_DISCOVERY = "Rust-Discovery-Licenses.html"
FRONTEND = "Frontend-Licenses.txt"
REPORTS = (RUST_APP, RUST_DISCOVERY, FRONTEND)


def frontend_notices(app: Path) -> str:
    lock = json.loads((app / "package-lock.json").read_text(encoding="utf-8"))
    sections = ["Nemory Model Server – frontend dependency notices"]
    for location, record in sorted(lock["packages"].items()):
        if not location or record.get("dev"):
            continue
        folder = app / location
        package = json.loads((folder / "package.json").read_text(encoding="utf-8"))
        name, version = package["name"], package["version"]
        if version != record["version"]:
            raise ValueError(f"{name} does not match package-lock.json. Run npm ci.")
        files = sorted(path for path in folder.iterdir() if path.is_file()
                       and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")))
        if not files:
            raise ValueError(f"No license notice was found for {name} {version}.")
        # The opener package includes an SPDX inventory. Its MIT terms are in the
        # Tauri workspace's separate LICENSE_MIT file.
        if name == "@tauri-apps/plugin-opener" and all(path.suffix.lower() == ".spdx" for path in files):
            license_text = app / "node_modules/@tauri-apps/api/LICENSE-MIT"
            files.append(license_text)
        texts = [f"[{path.name}]\n{path.read_text(encoding='utf-8-sig').strip()}" for path in files]
        sections.append(f"{name} {version} · {package['license']}\n\n" + "\n\n".join(texts))
    if len(sections) == 1:
        raise ValueError("No frontend packages were found in package-lock.json.")
    return "\n\n".join(sections) + "\n"


def generate(output: Path, cargo_about: str = "cargo-about") -> None:
    output.mkdir()
    (output / FRONTEND).write_text(frontend_notices(APP), encoding="utf-8")
    for manifest, report, features in (
        ("src-tauri/Cargo.toml", RUST_APP, ("--features", "tauri/custom-protocol,self-installer")),
        ("mdns/Cargo.toml", RUST_DISCOVERY, ()),
    ):
        subprocess.run(
            [cargo_about, "about", "generate", "--fail", "--locked", "--manifest-path", str(APP / manifest),
             "--config", str(INSTALLER / "about.toml"), *features,
             "--output-file", str(output / report), str(INSTALLER / "about-notices.hbs")],
            check=True,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--cargo-about", default="cargo-about")
    args = parser.parse_args()
    generate(args.output, args.cargo_about)
