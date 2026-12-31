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

    def test_reflected_tile_and_mosaic_exact(self):
        # Compare byte-for-byte to the previous full padding + packed output.
        halo, core = 40, 240
        positions = ((0,0),(0,1),(1,1),(1,0))
        for h,w in ((1,1),(2,3),(7,9),(239,241),(481,337)):
            with self.subTest(h=h,w=w):
                image=np.arange(8*h*w,dtype=np.float32).reshape(8,h,w)
                ny,nx=(h+core-1)//core,(w+core-1)//core
                padded=np.pad(image,((0,0),(halo,ny*core-h+halo),
                                    (halo,nx*core-w+halo)),mode="reflect")
                packed=np.empty((4,h,w),np.float32)
                mosaic=np.empty((h*2,w*2),np.float32)
                row_axis=ai_ort_backend.reflected_axis(h,core,halo)
                column_axis=ai_ort_backend.reflected_axis(w,core,halo)
                for y in range(0,h,core):
                    rows=row_axis[y:y+320]
                    for x in range(0,w,core):
                        columns=column_axis[x:x+320]
                        tile=ai_ort_backend.reflected_tile(image,rows,columns)
                        expected=padded[None,:,y:y+320,x:x+320]
                        self.assertTrue(tile.flags.c_contiguous)
                        self.assertEqual(tile.tobytes(),expected.tobytes())
                        prediction=tile[0,:4]
                        cy,cx=min(core,h-y),min(core,w-x)
                        packed[:,y:y+cy,x:x+cx]=prediction[:,halo:halo+cy,halo:halo+cx]
                        ai_ort_backend.write_mosaic_tile(mosaic,prediction,positions,y,x,cy,cx,halo)
                expected_mosaic=np.empty_like(mosaic)
                for plane,(dy,dx) in zip(packed,positions):
                    expected_mosaic[dy::2,dx::2]=plane
                self.assertEqual(mosaic.tobytes(),expected_mosaic.tobytes())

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