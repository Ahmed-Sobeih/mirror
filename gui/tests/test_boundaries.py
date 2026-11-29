#!/usr/bin/env python3
"""Fast tests for local input, storage locks, and archive boundaries."""
import fcntl
import hashlib
import io
import os
from pathlib import Path
import secrets
import stat
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from backend import amount_nusa, hex64, password_bytes, peer
from files import Problem, backup, restore, under, write_new


class Inputs(unittest.TestCase):
    def test_exact_nusa_and_rejected_amounts(self):
        self.assertEqual(amount_nusa("0.0000001"), 1)
        self.assertEqual(amount_nusa("9.0505"), 90_505_000)
        self.assertEqual(amount_nusa("1844674407370.9551615"), 2**64 - 1)
        for candidate in ("", "0", "-1", " 1", "1e6", "1,5", "0.00000001", "1844674407370.9551616"):
            with self.subTest(candidate=candidate), self.assertRaises(Problem):
                amount_nusa(candidate)

    def test_arguments_have_fixed_shapes(self):
        valid = secrets.token_hex(32)
        self.assertEqual(hex64(valid), valid)
        self.assertEqual(peer("[::1]:7441"), "[::1]:7441")
        self.assertEqual(peer("127.0.0.1:7442"), "127.0.0.1:7442")
        result = password_bytes("controlled-only")
        self.assertEqual(result, b"controlled-only\n")
        for bad in ("localhost:7441","127.0.0.1:7441; echo","0.0.0.0:1"):
            with self.assertRaises(Problem):
                peer(bad)
        with self.assertRaises(Problem):
            password_bytes("controlled\npasswd")

    def test_path_scope_and_no_follow(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            target = write_new(root / "owned", b"private")
            link = root / "link"
            link.symlink_to(target)
            self.assertEqual(under(str(target), (root,)), target)
            for bad in (link, root / "../outside", root / "missing"):
                with self.assertRaises(Problem):
                    under(str(bad), (root,))
            with self.assertRaises(Problem):
                under(str(target), (root,), new=True)


class Archives(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.original = self.root / "network"
        self.original.mkdir()
        self.node = self.original / "node"
        self.node.mkdir()
        (self.node / "control").mkdir()
        (self.node / "store").mkdir()

    def test_backup_refuses_rust_style_directory_lock(self):
        fd = os.open(self.node / "control", os.O_DIRECTORY)
        self.addCleanup(os.close, fd)
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        archive = self.root / "blocked.zip"
        with self.assertRaises(Problem) as error:
            backup(self.original, archive, [self.node])
        self.assertEqual(error.exception.code, "node_busy")
        self.assertFalse(archive.exists())

    def test_archive_checked_before_restore_and_source_retained(self):
        data = self.original / "record"
        write_new(data, b"controlled\n")
        archive = self.root / "network.zip"
        check = backup(self.original, archive, [self.node])
        self.assertEqual(hashlib.sha256(archive.read_bytes()).hexdigest(), check)
        with self.assertRaises(FileExistsError):
            restore(archive, self.original)
        restored = self.root / "restore"
        previous = os.umask(0o077)
        self.addCleanup(os.umask, previous)
        self.assertEqual(restore(archive, restored), check)
        self.assertEqual(data.read_bytes(), (restored / "record").read_bytes())
        self.assertEqual(stat.S_IMODE((restored / "record").stat().st_mode), 0o600)
        archive.with_suffix(".sha256").write_text("0" * 64)
        with self.assertRaises(Problem):
            restore(archive, self.root / "corrupted")
        self.assertFalse((self.root / "corrupted").exists())

    def test_traversal_and_special_members_are_refused(self):
        cases = ["../escape", "/absolute", "dir\\file"]
        for i, name in enumerate(cases):
            archive = self.root / f"unsafe-{i}.zip"
            stream = io.BytesIO()
            with zipfile.ZipFile(stream, "w") as bundle:
                bundle.writestr(name, b"controlled")
            write_new(archive, stream.getvalue())
            write_new(archive.with_suffix(".sha256"), hashlib.sha256(stream.getvalue()).hexdigest().encode())
            with self.assertRaises(Problem):
                restore(archive, self.root / "unsafe")
            self.assertFalse((self.root / "unsafe").exists())


if __name__ == "__main__":
    unittest.main()
