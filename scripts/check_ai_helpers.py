#!/usr/bin/env python3
"""Offline unit tests for project-owned AI packing/progress and streaming hashes.

No model, third-party reference code, network, or user images are needed.
"""
import hashlib
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace, ModuleType
import sys
import numpy as np
# Unit tests inject a fake session and never execute ONNX.
try:
    import onnxruntime
except ModuleNotFoundError:
    sys.modules['onnxruntime']=ModuleType('onnxruntime')
import ai_ort_backend
import z30_denoise

class FixedSession:
    def get_inputs(self):
        return [SimpleNamespace(name="packed")]

    def run(self, _outputs, feeds):
        self.assert_shape(feeds["packed"])
        return [np.full((1,3,1024,1024),.25,dtype=np.float32)]

    @staticmethod
    def assert_shape(tile):
        if tile.shape != (1,4,512,512):
            raise ValueError(f"unexpected packed tile {tile.shape}")

class Helpers(unittest.TestCase):
    def test_exact_incremental_digest(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp)/"sample.bin"
            sample=bytes(range(256))*2050  # spans multiple stream chunks
            path.write_bytes(sample)
            expected=hashlib.sha256(sample).hexdigest()
            self.assertEqual(expected,ai_ort_backend.digest_file(path))
            self.assertEqual(expected,z30_denoise.digest(path))

    def test_progress_tracks_actual_completed_tiles(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp)/"synthetic.bayer"
            width,height=642,644
            with path.open("wb") as stream:
                np.asarray([width,height],dtype="<u4").tofile(stream)
                np.full((height,width),.25,dtype="<f4").tofile(stream)
            progress=[]
            output,stats=z30_denoise.restore(FixedSession(),path,overlap=384,
                                            report=lambda done,total:progress.append((done,total)))
            self.assertEqual(progress,[(0,4),(1,4),(2,4),(3,4),(4,4)])
            self.assertEqual(stats["tiles"],4)
            self.assertEqual(output.shape,(height,width,3))
            self.assertTrue(np.array_equal(output,np.full((height,width,3),.25,dtype=np.float32)))
            no_report,_=z30_denoise.restore(FixedSession(),path,overlap=384)
            self.assertTrue(np.array_equal(output,no_report))

if __name__=="__main__":
    unittest.main(verbosity=2)