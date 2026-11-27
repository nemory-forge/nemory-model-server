"""Build a self-contained Nemory setup from explicitly selected local inputs.

This script does not download dependencies or touch user/server/model folders.
All output paths must be new. Check the Windows release tests before distribution.
"""
import argparse
from pathlib import Path
from self_stage import prepare_stage
from self_package import build_bundle, join_stub_and_bundle

WEBVIEW_SHA256 = "d3cbe8fedb104282d745fff106993efead51ae94f5595a4e75804446a974f9c3"

def main():
    parser = argparse.ArgumentParser()
    for argument in ("runtime", "app", "starter", "webview", "mdns", "output"):
        parser.add_argument("--" + argument, type=Path, required=True)
    args = parser.parse_args()
    base = args.output.absolute()
    base.mkdir(exist_ok=False)
    files = prepare_stage(args.runtime, args.app, args.starter, args.webview, WEBVIEW_SHA256, base / "stage", mdns=args.mdns)
    print(f"Prepared {len(files)} files", flush=True)
    bundle = base / "setup.nmspkg"
    build_bundle(base / "stage", bundle)
    setup = base / "Nemory-Model-Server-Setup.exe"
    join_stub_and_bundle(args.starter, bundle, setup)
    print(f"Built: {setup}", flush=True)
    print("Intermediate stage and package are retained for inspection.", flush=True)

if __name__ == "__main__":
    main()
