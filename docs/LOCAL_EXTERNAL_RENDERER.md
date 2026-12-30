# Explicit local RGB16 renderer (Windows)

NefKon can optionally call a user-configured external program through a small,
vendor-neutral, local-file protocol. It is **not** a particular vendor's SDK or
a deployment of one. No vendor DLL, static library, resource, source binding,
absolute machine path or license is included in the build. Use only software
that the user is entitled to run for this purpose.

## Configuration

Set `NEFKON_EXTERNAL_RENDERER` to the absolute path to an explicitly trusted
executable, then run `nefkon.exe --engine=auto` or `nefkon-lab engines`.
The normal independent defaults do not change without this explicit setup.
Use `--engine=alternate` for strict validation, `--engine=rust` for the
unmatched independent engine, or `--engine=camera` for the independent
camera baseline. The local worker currently accepts as-shot NEF/NRW and EV;
all other effective editing parameters are routed to independent Rust in Auto
mode, and rejected in strict mode.

## Protocol v1

The host executes directly, without a shell:

```
worker --nefkon-render-v1 RAW EV MAX_EDGE ICC OUTPUT
```

RAW is a private temporary copy without any sidecar. EV is a finite value in
the host editing range. MAX_EDGE is zero for full resolution, nonzero for a
bounded preview. ICC is the supplied standard sRGB working profile, or an explicitly selected and validated target ICC for direct full-size delivery. OUTPUT
must be a newly created regular file with:

* 8-byte magic `NFRGB16\0`;
* little-endian u32 width, height and ICC length;
* exact ICC bytes returned by the worker;
* row-major orientation-normalized little-endian u16 R,G,B samples.

The worker must output true SDR RGB16 in the requested ICC, not merely echo a
profile tag onto different colors. The host checks lengths, sample bounds,
ICC bytes, dimensions and source hash; Windows Job containment and a bounded
120-second timeout prevent worker descendants from surviving cancellation.
Temporary worker inputs/outputs are removed automatically. The external
program is trusted user-selected code, not a security sandbox.

Full-resolution custom ICC export without resizing may render natively into the validated target profile, eliminating the otherwise required sRGB intermediate and avoiding a second transform. The ordinary preview, resize and independent-renderer working-space semantics are unchanged. Auto mode falls back for unsupported edits, missing executable or runtime
failure, and reports the actual provider in the preview, comparison and
export progress; failed fallback previews are not kept as cached external
results. Strict mode propagates the error and must not create an export.
Other platforms remain unchanged.

## Compatibility and legal boundary

The optional worker is not part of NefKon's source distribution or installer.
The generic protocol does not grant permission to use or redistribute
third-party proprietary SDKs. The relevant actual license must independently
permit the intended use; no claim of independent Rust implementation or
pixel-exact vendor equivalence is made merely because a wrapper is written
in Rust. See the independent engine report for details.

## Local acceptance, 2026-12-30

The independent Windows development snapshot now includes the 11 independent
look IDs and five fixed dynamic-range levels (continuous custom value still
available). They are independent NefKon effects, not a claim to implement
all native Picture Controls. The optional local process currently supports
as-shot SDR plus exposure; Style, WB, AI, geometry, flexible color and other
non-neutral edits do not pretend to be supported by that process.

Three local Z30 frames (two horizontal, one vertical) at 0/+1 EV were
compared at original RGB16 size and exactly the same target ICC with the
user's locally created reference files. The r17 integrated direct-target
export was pixel-for-pixel identical to the explicitly configured worker
output in all six cases. Reference code-value MAE (0–65535):
| Local frame | 0 EV | +1 EV |
|---|---:|---:|
| DSC_4301 | 0.9437 | 0.9964 |
| DSC_4345 (vertical) | 0.9928 | 1.0312 |
| DSC_4405 | 0.8835 | 0.9323 |

Raw SHA and target ICC match; the portrait result is 3712×5568. This compares
the local worker route, not NefKon's independent Rust algorithm with all
Nikon cameras. Maximum individual code error in these six cases was 34.
Full export including copy, hash, process and TIFF encoding took 7.76–8.74s
in this run; worker direct alone 5.79–7.57s. The intermediate-sRGB r16
route yielded 81.31/140.32 MAE in the 4405 0/+1EV case; the direct target
route removes that error without altering the ordinary working-space
pipeline.

Earlier r16 integration: actual -1/0/+1 EV rendered 5568×3712 RGB16 with
strictly increasing mean, and all 9 tests of actual/missing/failed/unsupported
routing passed, including pixel-exact independent fallback and strict
no-output error. The source remains untouched. r16/r17 full workspace
release regressions 383 passed, 0 failed, 45 not executed. See the untracked
local evidence output directories used with `scripts/windows/check-local-external.py`,
not public photos or third-party resources.

r18 final UI acceptance: full workspace release regression 384 passed,
0 failures, 45 not executed. The actual native and forced-runtime-failure
hidden Windows captures both exited normally, with original and copied RAW
SHA unchanged. The bottom status label visibly reads 本地外部显影 for the
successful external result and Rust 回退 for the failed-worker independent
result. Cached frames carry the actual structured source; loading and
failure states do not present stale native success. The r18 desktop release
EXE is 30,383,104 bytes; SHA256
ACB2ED88F3B91762135AA6DCBA5EFCAEEE994341A53A087EE1241327EE6C9202.
The qualified r17 CLI remains byte-identical after the r18 UI-only change
(SHA256 C7F57B40095E9D9CC5B6783B1CA2CD76814FEFDBC7A4A5B193F36D2EC931A63C).
