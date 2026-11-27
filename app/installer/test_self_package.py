import hashlib
import json
import struct
import tempfile
import unittest
from pathlib import Path

from self_package import build_bundle, join_stub_and_bundle, manifest


class ManifestTests(unittest.TestCase):
    def test_records_hashes_and_relative_paths(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "bin").mkdir()
            (root / "bin" / "app.exe").write_bytes(b"fixture")
            result = manifest(root)
            self.assertEqual(result, [{"path": "bin/app.exe", "size": 7,
                                       "sha256": hashlib.sha256(b"fixture").hexdigest()}])

    def test_rejects_models_and_keys(self):
        for name in ("model.gguf", "server-key.pem", "certificate.pfx"):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temp:
                (Path(temp) / name).write_bytes(b"private")
                with self.assertRaises(ValueError):
                    manifest(Path(temp))

    def test_bundle_contains_manifest_and_ordered_contents(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp) / "payload"
            root.mkdir()
            (root / "a.exe").write_bytes(b"first")
            (root / "b.dll").write_bytes(b"second")
            package = Path(temp) / "fixture.nmspkg"
            expected = build_bundle(root, package)
            with package.open("rb") as stream:
                self.assertEqual(stream.read(8), b"NMSPKG1\0")
                length = struct.unpack("<Q", stream.read(8))[0]
                document = json.loads(stream.read(length))
                self.assertEqual(document, {"schema": 1, "files": expected})
                self.assertEqual(stream.read(), b"firstsecond")
            with self.assertRaises(FileExistsError):
                build_bundle(root, package)
            self.assertTrue(package.exists())
            with self.assertRaises(ValueError):
                build_bundle(root, root / "bad.nmspkg")

    def test_experimental_executable_contains_bounded_package_and_checksum(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            stub = root / "stub.exe"
            stub.write_bytes(b"MZ" + bytes(100))
            package = root / "sample.nmspkg"
            package.write_bytes(b"NMSPKG1\0fixture")
            output = root / "setup-test.exe"
            join_stub_and_bundle(stub, package, output)
            data = output.read_bytes()
            self.assertEqual(data[-56:-48], b"NMSSET01")
            offset, size = struct.unpack("<QQ", data[-48:-32])
            self.assertEqual(data[offset:offset + size], package.read_bytes())
            self.assertEqual(data[-32:], hashlib.sha256(package.read_bytes()).digest())
            with self.assertRaises(FileExistsError):
                join_stub_and_bundle(stub, package, output)


if __name__ == "__main__":
    unittest.main()
