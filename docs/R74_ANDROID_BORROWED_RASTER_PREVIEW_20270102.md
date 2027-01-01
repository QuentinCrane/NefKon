# R74 Android borrowed neutral raster preview — 2027-01-02

Android 1.4.25 (36), normally merged shared Windows R71 f940ee5b7744cf8ec622830f75b3938cdb6b5e0c0c4bdd33fec1ee8e453e10bf, no schema/API changes. Android cached neutral sRGB JPEG/PNG/TIFF RGB8 or RGB16 now directly borrows exact prepared pixels through the existing JNI bitmap row copier rather than cloning the raster and allocating RGB16 only to quantize it back to RGB8. The original author recipe is validated first, only independent effective default appearance qualifies, actual color metadata must be sRGB, dimensions bounded <=1280. Old path remains for real edits, other pixel formats, color spaces, wide P3, geometry, invalid recipe, native full/detail and all exports. No cancellation or ownership semantics changed.

Host production module and row copier tests 3 passed, zero fail. Includes small/portrait/landscape images, RGB16 non-multiples of 257, row padding, metadata-only and bypass edits, invalid/non-neutral/non-sRGB/oversize/RGBA fallback. Actual Android JNI synthetic JPEG probe verifies neutral vs decoded reference and bypass equivalence, repeat/cancel; compiled only, no Android device.

Real 5568x3712 authorized Z30 JPEG fixture SHA 8AE2BF5AE1D35C4A4FA59F85B397EAF2C910D65735F83ACAD380D31FBBB0A6F3 decoded once and prepared at identical edge sizes. 51 alternating old/new pairs each, exact RGBA including padding every pair:
| edge | representation | old median ms | new median ms | avoided intermediate allocation bytes |
|---|---|---:|---:|---:|
|512|RGB8|.4092|.0593|1571328|
|512|RGB16|.4391|.1663|1047552|
|768|RGB8|1.1521|.1355|3538944|
|768|RGB16|.8531|.3809|2359296|
|1280|RGB8|3.2174|.4609|9826560|
|1280|RGB16|2.7413|1.3704|6551040|

RGB16 sample derived exactly from the same JPEG; synthetic unit test also checks arbitrary full-value RGB16 quantization. Host stage, not Android phone end-to-end latency, GPU, thermal or RSS measurement. Source hash unchanged. Shared R71 lab SHA D30C6920393BDB9F0D0C28CC93ECCF1FAD69A69A8458BD1396942FA8E92D0BCA rendered actual Android freehand/legacy geometry recipes at edge512 identical TIFF SHA to R67 (E82FB140FD546351F54EC62BA7DA44769728AC20F90B5522EDF0A452A1E45101 and A5575E5BF84483CCF84270D973BE15C24069F9B695CFE7CF780850A235CFE856); isolated NEF source SHA C65860153229E959330661F38EADED3FF3D29ED8787A2835FD52A3EB9FBB3B9A unchanged.

149 fresh JVM tests passed (forced rerun), Lint0/42, both native ABIs built, APK debug signing unchanged, 132 members and eight ELF with 16KiB alignment; no SDK, private source or model weights. Native ARM64 SHA cc4e9692eda55136ac6724b47094c57c12f0cf952a213a78053b4433c3671dfe, x86_64 1b341c97cc76e415645971ce685f7746c9d3795e2dbd522a39225d360abd5c36. APK101378445B SHA 4512B59A649739EAEEF748953B32DC510929C8F83CFE936F63FA758780D1C5FF; instrumentation SHA B4F2C27D94C2DFAF63E45CACF304E9EC7734173234151E2FAB22F6A1284B065D. No physical Android device; source-only branch, main unchanged.
