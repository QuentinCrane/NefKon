# R85 Android incremental catalog scan (2027-01-02)

Automatic SAF discovery now inserts or updates only changed discovery fields using a runtime-checked SQLite UPSERT (3.24+) or compatible insert/conditional-update fallback. Existing original URI/revision/tree, authored recipes, ratings, labels, masks, XMP, hashes, protection and favorites remain intact. A transaction-local temporary primary-key table reconciles seen membership: hide missing photos and reactivate only previously hidden seen keys, without resetting the entire tree and rewriting every row. It supports duplicate keys, cross-tree keys, NULL legacy discovery fields and empty scans; no persistent schema/recipe migration, no source deletion, same transaction boundary as before. The first 12 and later 512-photo progressive index batches remain.

## Controlled host evidence
50,000 synthetic rows using the production catalog schema, 100 unrelated tree rows, 5,000 preexisting authored recipes/metadata; same SQLite 3.49.1, DELETE journal/FULL, first 12 then 512 batches. Three paired alternating old/new rounds each, all complete logical rows exact including preserved authoring:

| Scenario | Old p50 | New p50 | Old durable photo-row changes | New changes |
|---|---:|---:|---:|---:|
| initial import | 921.325ms | 607.039ms | 200000 | 50000 |
| unchanged rescan | 1016.150ms | 199.973ms | 150000 | 0 |
| 500 add/remove, 1000 renamed | 1001.536ms | 247.377ms | 151000 | 2000 |

These measurements exclude SAF provider enumeration/decoding/UI and temporary table row inserts; row changes are SQLite changed photo rows, not disk byte writes. Host timing is not Android device timing. Exact production SQL constants also executed separately for both UPSERT/legacy paths with trigger rejecting any authored-column or unchanged update: nulls, duplicate seen keys, standalone reactivation from another tree, rollback and retry all passed. The actual Android SQLite instrument `incremental_gallery` compiles, but no handset/emulator execution is claimed.

## Package acceptance
206 fresh JVM tests, 0 failure/error/skipped; lint 0 errors/42 warnings; dual ABI production/debug instrument APK assembled. 132 members, 8 ELF LOAD alignments >=16KiB, debug v2 signature and zipalign verified, no restricted SDK/model weights/private photo fixtures. Native libraries byte-identical to R84. `NefKon-1.4.36-r85-incremental-catalog-scan-debug.apk`, 101656973 B, SHA256 23562DE1641E764A622CF84B42B62AF2F31A376D00BB672AF73F3F66ABBD7C38, versionCode47. Instrument SHA256 11C057FB93C7CD32F4F3E465FEDBF6D69CAB315A25FE6176E132550BAE52FD65. Local evidence `target/r85-android-verification/` (strict-run2/CSV, exact production SQL validation, final build, XML/Lint, APK audit).
