import hashlib
import tempfile
import unittest
from pathlib import Path
from dependency_notices import REPORTS
from self_stage import prepare_stage


class StageTests(unittest.TestCase):
    def fixture(self, base):
        runtime = base / "runtime"
        (runtime / "bin").mkdir(parents=True)
        (runtime / "runtime").mkdir()
        (runtime / "licenses").mkdir()
        (runtime / "licenses" / "Node-LICENSE.txt").write_text("Node.js license fixture", encoding="utf-8")
        notices = base / "dependency-notices"
        notices.mkdir()
        for name in REPORTS:
            (notices / name).write_text(f"Test notice: {name}", encoding="utf-8")
        (runtime / "bin" / "llama-server.exe").write_bytes(b"MZrouter")
        (runtime / "bin" / "cublas64_12.dll").write_bytes(b"CUDA placeholder")
        (runtime / "runtime" / "node.exe").write_bytes(b"MZnode")
        app = base / "app-source.exe"
        uninstall = base / "uninstall-source.exe"
        webview = base / "webview.exe"
        app.write_bytes(b"MZapp")
        uninstall.write_bytes(b"MZuninstall")
        webview.write_bytes(b"MZoffline")
        digest = hashlib.sha256(webview.read_bytes()).hexdigest()
        return runtime, app, uninstall, webview, digest

    def test_stage_is_complete_and_never_replaces_an_existing_destination(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            args = self.fixture(base)
            dest = base / "test stage"
            mdns = base / "discovery.exe"
            mdns.write_bytes(b"MZdns")
            entries = prepare_stage(*args, dest, mdns=mdns, dependency_notices=base / "dependency-notices")
            names = {entry["path"] for entry in entries}
            self.assertTrue({"app.exe", "uninstall.exe", "LICENSE.txt",
                             "nms-installed.marker",
                             "runtime-payload/runtime/node.exe", "runtime-payload/runtime/nms-mdns.exe",
                             "prerequisites/WebView2Setup.exe"}.issubset(names))
            self.assertFalse(any(name.startswith("runtime-payload/bin/") for name in names))
            self.assertTrue({f"runtime-payload/licenses/{name}" for name in (*REPORTS, "Node-LICENSE.txt")} <= names)
            with self.assertRaises(FileExistsError):
                prepare_stage(*args, dest, dependency_notices=base / "dependency-notices")
            self.assertEqual((dest / "app.exe").read_bytes(), b"MZapp")
            self.assertEqual(
                (dest / "LICENSE.txt").read_bytes(),
                (Path(__file__).resolve().parents[2] / "LICENSE").read_bytes(),
            )

    def test_rejects_missing_runtime_wrong_digest_and_private_files_before_staging(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            runtime, app, uninstall, webview, digest = self.fixture(base)
            dest = base / "stage"
            with self.assertRaises(ValueError):
                prepare_stage(runtime, app, uninstall, webview, "0" * 64, dest, dependency_notices=base / "dependency-notices")
            self.assertFalse(dest.exists())
            (runtime / "user.gguf").write_bytes(b"model")
            with self.assertRaises(ValueError):
                prepare_stage(runtime, app, uninstall, webview, digest, dest, dependency_notices=base / "dependency-notices")
            self.assertFalse(dest.exists())
            (runtime / "user.gguf").unlink()
            (runtime / "runtime" / "node.exe").unlink()
            with self.assertRaises(ValueError):
                prepare_stage(runtime, app, uninstall, webview, digest, dest, dependency_notices=base / "dependency-notices")
            self.assertFalse(dest.exists())

    def test_rejects_output_inside_source(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            args = self.fixture(base)
            with self.assertRaises(ValueError):
                prepare_stage(*args, args[0] / "nested", dependency_notices=base / "dependency-notices")
            self.assertFalse((args[0] / "nested").exists())

    def test_requires_node_and_dependency_notices(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            args = self.fixture(base)
            notices = base / "dependency-notices"
            (notices / REPORTS[0]).unlink()
            with self.assertRaises((ValueError, FileNotFoundError)):
                prepare_stage(*args, base / "stage", dependency_notices=notices)
            (notices / REPORTS[0]).write_text("Rust license fixture", encoding="utf-8")
            (args[0] / "licenses" / "Node-LICENSE.txt").unlink()
            with self.assertRaises((ValueError, FileNotFoundError)):
                prepare_stage(*args, base / "stage", dependency_notices=notices)
            self.assertFalse((base / "stage").exists())

if __name__ == "__main__":
    unittest.main()
