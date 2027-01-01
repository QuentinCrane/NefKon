# R81: Bounded memory for source-bound AI mask verification

Product commit 9f24e0e19d51a7c65c722a890605153138ee7c82baa7d7cb403db3090c254827.

Previously recipe saves, version saves, format-transfer validation and export's post-render verification loaded a full immutable render map even when only checking whether the source-bound assets were valid. The new validation-only entry uses one reusable bounded asset buffer. Both validation and rendering share exactly the same regular-file, canonical-path, source SHA256, complete asset SHA256, descriptor, dimensions, unique reference and cumulative 32MiB alpha budget checks. Rendering takes ownership and strips the descriptor in place instead of allocating a second full alpha array. No schema, alpha resolution, model, or original file changes.

Windows actual old/new validation-stage benchmarks: three alternating process pairs, each 30 measured calls after two warmups, exact original, sidecar, complete asset and sampled alpha fingerprints.
- Actual saved model-generated 393447-byte person mask: median 3.002 to 2.668ms; median process peak working set 7,438,336 to 6,868,992 bytes, peak pagefile/commit 2,527,232 to 1,867,776 bytes.
- Explicit synthetic maximum 8 x 2048 x 2048 alpha stress group with the same copied source: median 52.139 to 28.285ms; median peak working set 45,113,344 to 10,665,984 bytes; peak pagefile/commit 44,572,672 to 5,742,592 bytes. This is not the total memory of rendering/inference or a model-generated eight-mask fixture.
- A ninth valid-SHA maximum asset exceeded 32MiB: old loader, new verifier and new loader all rejected the same budget violation; the eight-asset fixture was restored byte-exactly.
- New test verifies duplicated references, disabled local group, external original change and corrupt asset rejection equivalently. Exact four targeted tests, entire release workspace 562 passed, 0 failed, 73 ignored; strict all-target Clippy passed.
- Shared desktop/core source; macOS device not exercised this round. Android independent integration and native tests are tracked separately.

Actual 512x341 RGB16 TIFF with the same sRGB ICC: complete files matched for the real model-mask recipe (F5B2B5C8296B1597C4468E7285F460164B944C54E09EA6EC2DFCA311267097F3) and the eight-mask stress recipe (9FC9449736627E782A517896F8AA200AC592EAB1DCE5D76E05402CBBFAE5DB75). Both contained nonzero local correction. Actual Windows UI on a fresh copy of the real model-mask photo saved local EV 0.3 to 0.5, closed, reopened at 0.5 and preserved original and immutable mask hashes. Android-authored real NEF/mask recipe also produced byte-identical 512 JPEG and TIFF across old/new host lab versions.
