# R87 Android catalog recipe reuse and revision parsing (2027-01-02)

A shelf traversal keeps at most four exact raw-text recipe keys (each <=65536 characters), discards the cache on completion, and parses unique rows normally. A repeated raw string gets a deeply read-only copy shared only with subsequent exact repeats; all nested native/color/curve/camera/mask/stroke lists are immutable. No global retention, hash-only matching or cross-photo mutable state. Default shared recipe is also fully frozen. Existing fallback for invalid/historical recipes and copy-on-write edit behavior remain. XMP presence no longer allocates a split list. Revision fields base/size/mtime/mapping key scan the original string directly, preserving sign, Unicode decimal digits, legacy delimiter semantics and overflow/null fallback; no identity or format migration.

## Measured host A/B
Isolated Kotlin/JDK17 benchmark against actual prior R86 compiled Recipe.parse, real 8151-byte Android-authored raster recipe and real freehand stroke recipe, 1500 detached string rows each, four alternating pairs. All 24,000 old/new recipe values exact and sampled canonical outputs byte-identical. Median time and calling-thread allocation:

| case | old ms | new ms | old bytes | new bytes |
|---|---:|---:|---:|---:|
| repeated recipe | 697.920 | 1.900 | 485816780 | 337640 |
| four alternating | 698.525 | 3.301 | 472965040 | 1282784 |
| mixed | 561.520 | 353.358 | 383659528 | 241383952 |
| unique | 679.117 | 697.075 | 485911408 | 486057832 |

Unique-only group did not accelerate (measured +2.6% time with noisy JIT; allocation +0.03%). No universal speed claim. 50,000 revision strings, seven alternating host pairs: 18.627 -> 4.702ms, 68,560,048 ->16,560,048 calling-thread bytes, exact 15,000 malformed/random strings and all BMP decimal digits/overflow edge checks. These are isolated host paths, not Android gallery end-to-end or memory peak/energy.

## Shared-core synchronization and product verification
Normal merge exact R81 common mask optimization `9f24e0e19d51a7c65c722a890605153138ee7c82baa7d7cb403db3090c254827`; both Android ABIs rebuilt. Actual copied Z30 512 sRGB with Android-authored raster recipe E6D04909... + 393447-byte asset D40E1E45... rendered on R79 and exact R81 host core: JPEG F02135A84FE37087ACB513C36D0B0F17914B29058D29FAA01F6CC4576E64590E, TIFF A24E119C1A769E8CCDEFCDAA57C074931E127FAE97C0B6919BE2564BBC3C40AE byte-identical; source SHA C65860153229E959330661F38EADED3FF3D29ED8787A2835FD52A3EB9FBB3B9A and recipe/asset unchanged. No model run or private original mutation.

215 fresh JVM tests, 0 failures/errors/skipped; Lint 0 errors/42 warnings; signed debug product/instrument APKs assembled. Eight ELF LOAD align >=16KiB, 132 package members, no model/SDK/private photo fixtures, zipalign/v2 signer checked. Native arm64 SHA c60bec6eb983e8af4083474ea92a59394b4fdd2cfaf5d247b2bbc9b72c744c54, x86_64 SHA ac7d6a322ca6737063429032395a2a2f5199794bc879f3bd2960c9819713f985. Product `NefKon-1.4.38-r87-catalog-recipe-reuse-debug.apk` 101673357B, SHA256 F652E0845922FD1D05D853C122B96EB7E6D7C4171FE73DDA24AD442A533628EF (versionCode49). Instrument SHA 60EFBE5959C4AD05192190D1C970C05361C65C2DF63FEA24975540815137A39C unchanged. Actual Android handset/AVD not available. Local evidence `target/r87-android-verification/` (paired CSV, source candidates, bench logs, actual raster interop result, final build/XML/lint/APK audit).
