"""Exercise tile packing without model weights, a GPU, or a camera file."""
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

import numpy as np

from z30_denoise import restore


class PoisonRim:
    def get_inputs(self):
        return [SimpleNamespace(name="input")]

    def run(self, _, inputs):
        tile = inputs["input"]
        if tile.shape != (1, 4, 512, 512):
            raise AssertionError(tile.shape)
        # Undo Bayer packing and deliberately invalidate a 192 px border.
        pixels = tile.reshape(2, 2, 512, 512).transpose(2, 0, 3, 1).reshape(1024, 1024)
        out = np.full((1, 3, 1024, 1024), np.nan, dtype=np.float32)
        out[:, :, 192:-192, 192:-192] = pixels[192:-192, 192:-192]
        return [out]


class Tiling(unittest.TestCase):
    def test_frame_edges_and_partial_last_tile(self):
        with TemporaryDirectory() as directory:
            path = Path(directory)/"sensor.bin"
            for h, w in [(8, 4), (640, 640), (642, 1282), (1152, 576)]:
                image = ((np.arange(h*w) % 8191)/8192).astype("<f4").reshape(h, w)
                with path.open("wb") as f:
                    np.array([w, h], dtype="<u4").tofile(f)
                    image.tofile(f)
                for overlap in (384, 448):
                    rgb, info = restore(PoisonRim(), path, overlap)
                    step = 1024-overlap
                    self.assertEqual(info["tiles"], ((w+step-1)//step)*((h+step-1)//step))
                    for channel in range(3):
                        np.testing.assert_array_equal(rgb[:, :, channel], image)
            with self.assertRaisesRegex(ValueError, "invalid model output"):
                restore(PoisonRim(), path, 128)


if __name__ == "__main__":
    unittest.main()
