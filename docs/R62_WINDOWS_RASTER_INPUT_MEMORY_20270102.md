# R62 Windows retained raster input

A fitted preview of a large, cached RGB8 image undergoing complex post-processing previously cloned the entire source and then immediately converted that clone into the renderer's owned RGB16 buffer. The source is now borrowed for the existing RGB16 conversion, then retained in the same bounded cache. The neutral path preserves RGB8 precision; full-size, unrecognized color spaces and uncommon formats retain the established path.

On the same 5568 × 3712 Z30 JPEG and complex exposure/contrast/shadows/color-boost edit, 12 alternated pairs yielded median renderer time 134.369 → 123.873 ms (-7.81%). The output RGB16 SHA-256 was identical for all measured runs. Separate old/new processes, three each and 12 iterations per process, gave median peak working set 262,881,280 → 201,048,064 bytes (-23.52%) and sampled peak private memory 255,528,960 → 193,568,768 bytes (-24.25%). This is the targeted raster rendering process, not the complete desktop app or GPU memory. The original file SHA-256 remained unchanged.

Unit coverage compares the former and new full render and thumbnail bytes for RGB8, normal complex tone/color, B&W mix, rotation, neutral/bypass, and RGB16 fallback. No resampling, color algorithm, export representation, source cache limit or file format is changed.
