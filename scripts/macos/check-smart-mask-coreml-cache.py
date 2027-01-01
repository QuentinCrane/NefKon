#!/usr/bin/env python3
"""No model; test lifecycle, validation, cleanup, and cache isolation."""
import json
import os
from pathlib import Path
import stat
import subprocess
from unittest.mock import patch
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
SOURCE = Path(__file__).resolve().parents[2] / "apps" / "desktop" / "src"
sys.path.insert(0, str(SOURCE))
import smart_mask_coreml_cache as c


KEY = c.make_key("1"*64, "2"*64, "1.22.0",
                 {"ModelFormat":"NeuralNetwork","MLComputeUnits":"ALL"}, "worker-1")


class Cancelled(RuntimeError):
    pass


class CacheTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.base = Path(self.temp.name)
        self.root = self.base / "SmartMask"
        self.leases = []

    def tearDown(self):
        for lease in self.leases:
            lease.close()
        self.temp.cleanup()

    def acquire(self, key=KEY, check=lambda:None):
        lease = c.CacheLease.acquire(self.root, key, check)
        if lease:
            self.leases.append(lease)
        return lease

    def populate(self):
        lease = self.acquire()
        self.assertEqual(lease.state, "miss")
        (lease.path / "nested").mkdir()
        (lease.path / "nested" / "blob").write_bytes(b"compiled")
        self.assertTrue(lease.seal())
        lease.close()
        return self.root / c.COMPILED

    def test_miss_hit_content_hash_and_no_rewrite(self):
        path = self.populate()
        mani = self.root / c.MANIFEST
        snapshot = [(p, p.stat().st_mtime_ns, p.read_bytes()) for p in [mani, path/"nested/blob"]]
        hit = self.acquire()
        self.assertEqual(hit.state, "hit")
        self.assertTrue(hit.seal())
        hit.close()
        for p, mtime, data in snapshot:
            self.assertEqual(p.stat().st_mtime_ns, mtime)
            self.assertEqual(p.read_bytes(), data)
        self.assertEqual(stat.S_IMODE(self.root.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE(mani.stat().st_mode), 0o600)

    def test_single_active_lock_and_clear_busy(self):
        lease = self.acquire()
        self.assertIsNone(self.acquire())
        self.assertEqual(c.clear(self.root), "busy")
        self.assertTrue(lease.path.exists())
        lease.close()
        self.assertEqual(c.clear(self.root), "cleared")
        self.assertFalse((self.root/c.COMPILED).exists())

    def test_separate_process_sees_busy(self):
        lease = self.acquire()
        script = "import sys, pathlib;sys.dont_write_bytecode=True;import smart_mask_coreml_cache as c;print(c.clear(pathlib.Path(sys.argv[1])))"
        result = subprocess.run([sys.executable, "-c", script, str(self.root)],
                                cwd=SOURCE,
                                capture_output=True, text=True, timeout=5, check=True)
        self.assertEqual(result.stdout.strip(), "busy")
        self.assertTrue(lease.path.exists())

    def test_foreign_owner_declines_without_chown(self):
        path = self.populate()
        # Simulate foreign UID without elevated chown; never mutate real ownership.
        with patch.object(c.os, "getuid", return_value=os.getuid() + 1):
            self.assertIsNone(self.acquire())
            self.assertEqual(c.clear(self.root), "unavailable")
        self.assertEqual((path / "nested/blob").read_bytes(), b"compiled")

    def test_partial_miss_cleanup(self):
        lease = self.acquire()
        (lease.path/"partial").write_bytes(b"partial")
        lease.close()
        self.assertFalse((self.root/c.COMPILED).exists())
        self.assertFalse((self.root/c.MANIFEST).exists())
        self.assertEqual(self.acquire().state,"miss")

    def test_next_start_clears_abandoned_partial(self):
        lease = self.acquire()
        (lease.path/"partial").write_bytes(b"partial")
        # Simulate abruptly terminated worker: drop OS descriptors, no close cleanup.
        os.close(lease.lock_fd);os.close(lease.root_fd);lease.closed=True
        next_lease=self.acquire()
        self.assertEqual(next_lease.state,"miss")
        self.assertEqual(list(next_lease.path.iterdir()),[])

    def test_same_size_tampered_file(self):
        path=self.populate()
        blob=path/"nested/blob"
        before=blob.stat()
        blob.write_bytes(b"TAMPERED")
        os.utime(blob, ns=(before.st_atime_ns,before.st_mtime_ns))
        next_lease=self.acquire()
        self.assertEqual(next_lease.state,"miss")
        self.assertEqual(list(next_lease.path.iterdir()),[])

    def test_key_change_and_corrupt_manifest(self):
        self.populate()
        key={**KEY,"worker_version":"worker-2"}
        lease=self.acquire(key)
        self.assertEqual(lease.state,"miss")
        (lease.path/"new").write_bytes(b"new")
        self.assertTrue(lease.seal());lease.close()
        (self.root/c.MANIFEST).write_bytes(b"not-json")
        self.assertEqual(self.acquire(key).state,"miss")

    def test_owner_permissions_and_root_redirect(self):
        self.root.mkdir(mode=0o755)
        self.assertIsNone(self.acquire())
        self.root.chmod(0o700)
        self.root.rmdir()
        target=self.base/"target";target.mkdir(mode=0o700)
        self.root.symlink_to(target, target_is_directory=True)
        self.assertIsNone(self.acquire())
        self.assertEqual(c.clear(self.root),"unavailable")
        self.assertTrue(target.exists())

    def test_compiled_symlink_and_nested_symlink_safe(self):
        path=self.populate()
        target=self.base/"outside";target.write_text("unrelated")
        (path/"foreign").symlink_to(target)
        self.assertIsNone(self.acquire())
        self.assertEqual(c.clear(self.root),"unavailable")
        self.assertEqual(target.read_text(),"unrelated")
        (path/"foreign").unlink()
        # A top-level compiled symlink is also forbidden.
        self.assertEqual(c.clear(self.root),"cleared")
        dest=self.base/"external-dir";dest.mkdir()
        (self.root/c.COMPILED).symlink_to(dest,target_is_directory=True)
        self.assertIsNone(self.acquire())
        self.assertEqual(c.clear(self.root),"unavailable")
        self.assertTrue(dest.exists())

    def test_manifest_and_lock_symlink_safe(self):
        path=self.populate()
        mani=self.root/c.MANIFEST
        original=mani.read_bytes()
        other=self.base/"foreign";other.write_bytes(original)
        mani.unlink();mani.symlink_to(other)
        self.assertIsNone(self.acquire())
        self.assertEqual(c.clear(self.root),"unavailable")
        self.assertEqual(other.read_bytes(), original)
        mani.unlink()
        lock=self.root/c.LOCK
        lock.unlink();lock.symlink_to(other)
        self.assertIsNone(self.acquire())
        self.assertEqual(c.clear(self.root),"unavailable")
        self.assertEqual(other.read_bytes(),original)

    def test_limit_and_cleanup(self):
        lease=self.acquire()
        old=c.MAX_BYTES;c.MAX_BYTES=16
        try:
            (lease.path/"big").write_bytes(b"a"*17)
            self.assertFalse(lease.seal())
            self.assertTrue(lease.path.exists())  # do not delete while ORT owns lease.
            self.assertFalse((self.root/c.MANIFEST).exists())
        finally:
            c.MAX_BYTES=old
        lease.close()
        self.assertFalse((self.root/c.COMPILED).exists())

    def test_file_and_directory_ceilings(self):
        lease=self.acquire()
        old_files,old_dirs=c.MAX_FILES,c.MAX_DIRS
        c.MAX_FILES=2;c.MAX_DIRS=1
        try:
            for name in ["a","b","c"]:(lease.path/name).write_bytes(b"x")
            self.assertFalse(lease.seal())
            (lease.path/"c").unlink()
            (lease.path/"d1").mkdir();(lease.path/"d2").mkdir()
            self.assertFalse(lease.seal())
        finally:
            c.MAX_FILES,c.MAX_DIRS=old_files,old_dirs
        lease.close()
        self.assertFalse((self.root/c.COMPILED).exists())

    def test_cancel_during_hash_propagates_without_losing_existing_cache(self):
        path=self.populate()
        checks=0
        def cancel():
            nonlocal checks
            checks+=1
            if checks>=4:raise Cancelled()
        with self.assertRaises(Cancelled):
            self.acquire(check=cancel)
        self.assertTrue(path.exists())
        self.assertEqual(self.acquire().state,"hit")

    def test_explicit_clear_preserves_unrelated_root(self):
        path=self.populate()
        unrelated=self.base/"unrelated";unrelated.mkdir()
        (unrelated/"marker").write_text("keep")
        self.assertEqual(c.clear(self.root),"cleared")
        self.assertFalse(path.exists())
        self.assertFalse((self.root/c.MANIFEST).exists())
        self.assertEqual((unrelated/"marker").read_text(),"keep")
        self.assertEqual(c.clear(self.root),"cleared")
        extra=self.root/"unknown";extra.write_text("keep")
        self.assertEqual(c.clear(self.root),"unavailable")
        self.assertEqual(extra.read_text(),"keep")

if __name__=="__main__":
    unittest.main(verbosity=2)
