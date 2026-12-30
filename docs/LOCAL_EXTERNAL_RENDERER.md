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
camera baseline. The v1 worker accepts as-shot SDR NEF/NRW and EV; a v2-capable worker also accepts explicit named native white-balance, Picture Control and Active D-Lighting requests. Other effective editing parameters are routed to independent Rust in Auto mode, and rejected in strict mode. File-specific support is verified by the worker.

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

## Native control extension v2

An explicitly opted-in process can also accept:
```
worker --nefkon-render-v2 RAW EV MAX_EDGE ICC OUTPUT OPTIONS
```
OPTIONS is a bounded UTF-8 line file. Only named semantic parameters are
transferred (no vendor ABI or numeric vendor IDs). Examples:
```
wb=daylight
kelvin=0
picture=vivid
adl=high
```
The worker must actually apply each requested parameter, verify the file's
supported list/range and read back the resulting values before producing the
same RGB16 + ICC envelope as v1. An unavailable control, out-of-range
temperature, unsupported profile, or failed readback must be an error, not
a successful default image. Old v1 programs continue to work for neutral
recipes; a v2 failure in Auto mode falls back explicitly.

The desktop stores native fields separately: `native_wb`, `native_kelvin`,
`native_picture`, `native_adl` (stable NefKon IDs, zero is unset; older
recipes omit these fields). Native settings are separate from independent
look IDs and dynamic-tone sliders, with independent controls retained for
use on other platforms. Where needed, independent approximate equivalents
are used in Rust, and status explicitly reads "Rust 近似" rather than
pretending the original setting was applied. Explicit user edits are
preserved. Strict mode refuses unsupported combinations. No proprietary
code or runtime is included.

### Actual local validation, r19

Five Z30/older NEF/NRW samples were queried from the user-configured local
worker. The three Z30 files list 28 compatible Picture Control IDs while
older NEF/NRW list seven. The chosen camera-compatible color process is not
the same as the latest Picture Control system. Current Z30 compatible lists
do not include Flexible Color or the more recent monochrome modes; an
unsupported selection is rejected. ADL and WB capability are distinct;
an SDK may report a control but still fail at rendering a particular format.
There is no claim of all camera/format controls, Flexible Color, custom
profiles, independent sliders, HDR or full SDK implementation.

The worker directly tested Auto with explicit 6500 K, native daylight
(default 5200 K, observed range 2500–7042 K), native Vivid, monochrome,
ADL High and combined controls. Daylight 10000 K and Flat on older NEF
were rejected. Older NEF portrait was accepted. An initial NRW ADL test read back Low but a redundant High quality setter failed. After checking the already effective quality before setting it, actual NRW Low rendered successfully at 4608×3456; the final integrated original-size output equals the direct worker pixel-for-pixel. Native Vivid initially inherited the photographed
Portrait contrast −3/saturation −1 and differed markedly from the reference;
explicit style switching now resets those offsets and uses the native
quick-sharpening baseline. In this Z30 case Vivid readback contrast 0,
saturation 0 and sharpness 4 gave NX reference MAE 1.0614 at 0EV and
1.0103 at +1EV.

All seven full-integration cases passed
(`scripts/windows/check-native-controls.py`): five native rendered outputs
(Vivid 0/+1, WB, ADL, and combined), each original-size RGB16, identical
target ICC and pixel-for-pixel equal to direct worker output; two
unsupported/out-of-range cases generated no strict output, and Auto
fallback was pixel-identical to explicitly independent approximate output.
All original, isolated RAW and saved recipe hashes remain unchanged.
Workspace r19 release regression: 386 passed; 0 failed; 45 not executed.
Outputs are local research evidence, not included in Git or distributable.

### Final r20 desktop/UI and cross-camera regression

The native choices on both layouts are compact expandable rows, not
ambiguous independent preset controls. Using the actual Windows
accessibility UI on a segregated test copy, selected native daylight,
Vivid, and ADL High. The app saved `native_wb=3`,
`native_picture=3`, `native_adl=4`, and restarted without changing the
recipe hash; the reopened screenshot and actual provider label confirm
all three selected settings. See `scripts/windows/check-native-controls-ui.ps1`.
The older r19 popup-based accessibility trial failed; the r20
keyboard-accessible expandable rows were actually tested and passed.

Additional full-size cases: older 1017.NEF Portrait (3872×2592), 4337.NRW
ADL Low (4608×3456) and neutral 4405 default reproduced by the prior
r18 worker all matched direct worker output exactly, with identical ICC,
source RAW and recipe bytes. The default 4405 NX reference MAE remains
0.8835. These are functional cross-camera comparisons, not universal
camera validation.

The final desktop r20 release is 30,389,760 bytes, SHA256
226913AF72D37DEB557A41F6ED56F9D8F08126C8C730FD077C2DEEE1602002D8;
workspace regression 386 pass / 0 fail / 45 not executed. The CLI SHA
5208F23CA4ADED2209BAE6CEB90048FBC74C4CF2DCBAF6026A777CD938D551E0
is identical to the tested r19 CLI. Older r18 can continue to serve as
a rollback for legacy recipes without the new native keys; use r20
independent mode to approximate a new native recipe while preserving the
requested settings. Android recipe parsing/serialization preserves the
new fields; Android build and native rendering were not performed.

Remaining work: advanced Picture Control parameter mapping (contrast,
saturation, clarity, sharpness, tone curves), native tint, latest color
process selection/metadata, Flexible Color, AI RAW denoise and RAW
geometry compatibility still require independent capability and
reference tests. The new UI does not claim all native SDK features.

## r21: native processing system, tint and advanced Picture Control (Windows)

The optional local provider accepts process=latest|camera, tint (only with
explicit WB), and pc-contrast, pc-saturation, pc-brightness, pc-hue,
pc-sharpness, pc-clarity, pc-mid-sharp in the existing v2 option file.
picture=flexible selects the Flexible Color base preset only. Missing keys
keep the current native setting; explicit zero is distinct from absence.
The host validates finite values and stable IDs; the worker checks per-file
capabilities, ranges, steps and readback. Auto fallback is labelled Rust;
latest processing and Flexible Color themselves have no exact independent
equivalent. Strict failure does not publish output.

The isolated Z30 sample reported 28 camera-compatible PC modes and 32 latest
modes, including rich portrait, flat/deep mono and Flexible Color. Observed
Standard ranges: contrast/saturation/hue -3..3, brightness -1.5..1.5,
sharpening -3..9, clarity/mid-sharp -5..5, increments 0.25. Not universal.
Tint setter initially did not roundtrip as-shot WB despite success; explicit
daylight/auto WB roundtripped +2/-2. Highlight/shadow -0.75/+0.75 did not
roundtrip in Standard even with latest system; not exposed as native tools.
Flexible Color mixer and grading ranges were populated only under latest
processing; mixer, grading and curve implementation remain unverified.

Acceptance: scripts/windows/check-native-advanced.py produced 7/7 cases.
Four new supported full-size cases (seven advanced PC controls, portrait
orientation 3712x5568 with WB/tint, latest Flat Mono, latest Flexible Color
base) plus legacy default were pixel-identical to private worker RGB16 at
exactly the same target ICC. Legacy default matched r20 worker pixel-for-pixel
and NX TIFF mean code error 0.88355/65535. Rejected off-grid contrast and
monochrome saturation produced no strict output; Auto fallback matched
explicit Rust pixel-for-pixel. Original and isolated RAW and recipe hashes
remained unchanged. The new parameters lack same-settings independent NX
TIFF truth, so this is SDK worker agreement, not a new NX parity claim.

Hidden Windows UIA test scripts/windows/check-native-advanced-ui.ps1 selected
Daylight, Tint explicit zero, latest system, Standard, contrast explicit zero;
saved and reopened recipe SHA unchanged with actual local external preview.
Evidence: target/Open-Denoise-Benchmark/LocalNativeAdvanced-20261230-r21.
Release workspace 386 passed, 0 failed, 45 ignored + additional targeted test
passed for explicit zero, invalid values and bypass. Android parser/transfer
retains native fields, but native provider is not implemented there and this
round did not build or test Android. Local SDK helper/runtime is not packaged,
published or included in Git. r20 executable and worker remain rollback.

## r22: native Flexible Color mixer, grading and tonal parameters

The native provider now writes and reads back all 41 flexible fields: six tone
parameters (contrast, highlight, shadow, white level, black level, saturation);
eight H/C/L bands (red, orange, yellow, green, cyan, blue, purple, magenta);
three H/C/L grading zones (shadow, midtone, highlight); shared blending and
balance. The v2 options are flex-tone (6 integers), flex-mixer (24 integers),
flex-grading (9 integers), flex-shared (2 integers). A missing group keeps the
native value, an explicit group persists even when neutral, blending=50 and
balance=0 were read from the actual default mode. Each parameter's real
available range/step and the active native Flexible Color mode are checked
by the worker before setter/readback. Host validates shape and bounds.

Selecting Flexible Color switches to the latest native process. The desktop
UI offers compact eight-band selection, three individual grading views and a
three-way view. All reuse the same arrays and a single blending/balance pair.
Tonal fallback uses independent equivalents; native band mixer/grading have
no exact independent equivalents. Unsupported mode or runtime failure is
never labelled as native. Android recipe parser preserves the new arrays;
no Android native processing or build/test is claimed.

Actual isolated Z30 preview tests changed each group and all jointly, read
back all 41 submitted numeric parameters exactly, and demonstrated separate
pixel outputs for tone, mixer, grading and combination. Eight color index
response tests identified red/orange/yellow/green/cyan/blue/purple/magenta
ordering (limited cyan/purple pixels on this scene), and the three grading
rows demonstrably affect low/middle/high luma ranges. This is a sampled
semantic check, not a general calibration of all colors. Curve probe: the
native SDK's user-defined-curve flag changed from false to true and read
back true, but there is no documented setter for arbitrary curve points in
the supplied interface. The tag type is marked unsupported, and the only
exposed tag operations are get. A flag is not a node editor; arbitrary native
curves remain unimplemented, and existing independent curves are not claimed
as original SDK operations. Native lens/detail/HDR remain future work.

Full-resolution same-ICC acceptance: scripts/windows/check-native-flexible.py
7/7 cases passed. Four new supported cases (full combination, mixer alone,
grading/shared alone, tone on 3712x5568 portrait) and two legacy r21-reference
cases are pixel-identical to the actual native bridge at RGB16 and exact ICC.
The full/mixer/grading/base output hashes differ. The incompatible-mode case
strictly rejected without output, Auto equals explicit Rust pixel-for-pixel.
Invalid range was rejected in direct worker probe. Old default matches r21
worker and its same-ICC NX TIFF MAE 0.88355/65535; no independent NX references
exist for the new settings. All isolated RAW and recipe SHA values preserved.

Evidence: target/Open-Denoise-Benchmark/LocalFlexibleColor-20261230-r22.
Windows workspace release tests 388 passed, 0 failed, 45 ignored. Actual
hidden UIA selected native Flexible Color and all groups, set blending=65 and
balance=-20, switched grading views and verified preservation, saved/reopened
recipe without source or recipe mutation. Versioned r21 app and private
worker remain. As before, optional local worker uses the proprietary SDK
runtime supplied by the user; no SDK files, sample RAWs or binary artifacts
are included in the source checkpoint or redistributed.

Additional UIA case: red chroma -22, blue hue +17, middle-grade hue 205 and chroma 24 persisted. Switching shadow, highlight, three-way and back to middle preserved the shared 65/-20 pair. Two isolated UI copies (48,038,960 bytes) were safely removed; saved evidence and rollback hashes remain.

## r23: native camera detail, dehaze, portrait balance and film grain

The local v2 provider now accepts nr=off|low|normal|high, dehaze=0..9,
portrait=hue,brightness (-3..3 step 0.25), and grain=intensity,size
(0..6, small|medium|large). These controls are persistent and distinct from
AI RAW denoise and independent processing. Camera NR is traditional
camera/SDK noise reduction, not an AI denoising model. Missing controls retain
the native/as-shot value; explicit zero is preserved for numeric fields.
The private worker verifies actual capability and setter/readback before
rendering. Independent fallback has approximate NR/dehaze/grain intensity;
no exact native grain size or portrait-balance analogue is claimed.

Capability survey of 15 local Nikon RAW examples (Z30, older NEF and NRW):
14/15 offered camera NR, 11/15 dehaze, 15/15 film grain, 10/15 portrait
impression balance. None allowed native skin softening or pixel-shift NR,
so these are not exposed as verified application controls. Private probes
strictly rejected them without output on Z30. The supplied SDK public
interface has no verified writable lens distortion, vignette or chromatic
aberration controls; lens metadata getters are not correction setters.
Existing independent lens corrections remain independent. Four separate
SDR samples tested for HDR switching (Z30, two public NEF and NRW) all
returned NotSupported (3) and remained SDR on readback. No HDR TIFF or
transfer-function claim follows from 16-bit SDR output. Native HDR, native
geometry and arbitrary native curve node editing remain to verify.

Preview readback tests: camera NR four modes produce distinct RGB16 hashes;
dehaze 0 and 9 differ; portrait 1.25/-0.75 and combined controls read back;
film grain 0 vs 6 differs, while repeated grain 6 produces differing pixels
by design. Thus deterministic cases use exact equality against independent
invocations of the local SDK bridge; grain acceptance compares independent
repeat and host-versus-bridge pixel errors statistically, not exact hashes.
Full-size high ISO tests include sampled gradient statistics (texture and
noise jointly contribute, not a calibrated denoising-quality benchmark).

Windows release workspace tests: 389 passed, 0 failed, 45 ignored. Actual
hidden UIA selected camera NR High, dehaze 7, portrait hue 1.25/brightness
-0.75 and grain intensity 4/size Large. Recipe saved and reopened unchanged;
original/isolated RAW hashes unchanged; actual native preview screenshot.
Android recipe parser retains these native parameters; no Android native
provider or Android build/test is claimed. All outputs are local; the SDK
runtime remains user-provided and private, not part of source distribution.

Full-resolution acceptance: scripts/windows/check-native-detail.py, 11/11
cases. Six new deterministic SDR renders (four NR modes on 5568x3712 high
ISO Z30, dehaze on 4608x3456 NRW, portrait/dehaze/NR on 3712x5568) and two
r22 legacy reference renders were pixel-identical to bridge RGB16 with
exact target ICC. Native grain ran three full-size renders: native-vs-native
MAE 4291.88 code values and host-vs-worker MAE 4256.16, ratio 0.9917, showing
similar stochastic variability rather than exact equality. Two unsupported
cases (NR on NRW, dehaze on older NEF) strict failed in 0.39/0.35 s with no
output; Auto fallback completed 2.07/1.53 s and matched explicit Rust pixel-
for-pixel. High ISO central region luma/chroma absolute gradients: NR off
2057.28/427.44, low 1789.43/213.12, normal 1319.88/165.30, high
1055.81/121.54 (includes texture; not a clean-reference quality metric).
Original and recipe hashes unchanged in every case. Deterministic native
host full export 7.58–10.09 seconds in this run. r22 Flexible Color recipe
pixel hash and default output unchanged; legacy default NX TIFF MAE
0.88355/65535. No separate NX matching reference for new controls.
Evidence target/Open-Denoise-Benchmark/LocalNativeDetail-20261230-r23.
One isolated UI trial (24,165,648 bytes) cleaned after hashes verified;
versioned r22 application and bridge preserved.

## r24b: optional provider and two Windows editions

Local SDK remains an external process; the public edition contains no Nikon
runtime or private adapter. Both Windows editions use byte-identical, path-
remapped application and CLI files. Private edition adds only the user's
preconfigured local provider manifest (never share it). Public edition starts
independently and can explicitly enroll a compatible, locally authorized
provider, or build and register one from a user-authorized local workspace.
An official SDK download alone is not a compatible bridge. See
CONNECT_LOCAL_PROVIDER.md.

Verified on Windows: 392 workspace tests passed, zero failed, 45 ignored.
Both actual isolated NSIS install/uninstall tests, payload/hash/privacy scan,
independent and native full-resolution export, registration/persistence,
tamper rejection, and installed GUI startup passed. GUI automation also
entered an invalid provider path, enrolled the real provider, confirmed native
startup, and disconnected/reopened. The offline build-and-enroll script was
tested with the user's private workspace; it does not copy the official runtime.
The public candidate is not a license-cleared release: rawler 0.8.0 is LGPL-2.1;
the application license and corresponding-source/relinking obligations require
review before distribution. Evidence:
target/Open-Denoise-Benchmark/LocalProvider-20261231-r24.


## r25: hybrid rendering, capabilities, and interaction QA

Auto mode retains the verified local native RGB16 base when compatible
independent post-processing (curves, tone, crop/rotation and RGB adjustments)
is added; explicit strict native mode still rejects mixed unsupported
processing. Bayer/AI requests remain independent; renderer labels expose the
actual path. Native base preview cache is bounded per prepared photo and
invalidated on changed native parameters/source/worker. Full delivery is not
cached. On a DSC_4405 sample, cold native 2250.564 ms, warm hybrid 85.420 ms,
warm native 38.756 ms, changed EV 2193.908 ms, cancellation 174.816 ms.
Full hybrid 3156x4734 RGB16 exactly matches the independent post-process
of the same verified native base and target profile.

Native controls now use a separate, optional semantic capability probe;
activation uses read-back values (not arbitrary numeric zero), missing
ranges stay disabled, and original values can be restored explicitly. Five
real NEF/NRW files, three controls each, yielded 15/15 pixel-identical
activation comparisons. The latest-only capability cache and preview event
source identity prevent stale generations from overwriting another photo.
Common controls are regrouped; English/Chinese search includes native tools.
Rapid three-photo transitions and 17 accepted actual frame events all
matched generation and source; Ready histogram population matched image size.
Physical 1280x720 at 125% DPI: native Flexible Color controls, eight-color
mixer, and three-way grading reachable; Escape dismisses focused Save As.
Before/after shortcut is available after slider focus, not while entering text.

Actual Greycard AI system test (both photos and model unchanged): explicit
cancellation, switching during actual inference, missing-model preservation,
same-session Retry after a verified local copy, cached strength change and
AI off returning to native base all passed. Retry completed in 9685 ms
from request; no obsolete recipe commit. Latest workspace suite 400 passed,
zero failed, 45 ignored before cross-platform-only code changes. Evidence:
target/Open-Denoise-Benchmark/Hybrid-20261231-r25 (hybrid-final.log,
workspace-final3.log, ui-trace, ui-compact-final, ui-ai6).

## r26: shared native preview LRU, verified runtime identity, platform synchronization

For a registered provider, exact Windows file identity and ChangeTime are
checked against the enrolled adapter and runtime dependency stamps before
and after rendering/probing. A changed or unavailable stamp triggers full
manifest/hash verification; an invalid dependency cannot be hidden by
cached previews. Legacy explicit process overrides have no dependency
manifest and are limited to executable identity. Preview bases are shared
only within one provider registry (up to four entries and 48 MiB), keyed
by full source content, path, effective native edits, quality and provider
fingerprint. LRU locks are released before the external SDK work. Full
resolution exports remain uncached.

The r25 corresponding-source ZIP was an interim candidate: the actual
build had two pre-existing unstaged project-owned Python helper changes
embedded by include_str/include_bytes. The r26 revision includes those
streaming SHA and true tile-progress updates, verified with synthetic
unit tests. Build provenance now records all actual compiler input and
binary hashes before the corresponding-source archive is produced; the
archive must match each input byte hash. The previously demonstrated
r25 rawler relink remains a local NRW/library proof but is not a claim
of byte-exact correspondence for the two embedded AI helpers.

The SDK is still a local external process. The private same-device
installation may point to the user's verified local runtime in a stable
private application-data directory rather than a disposable research
build directory. Neither public distribution candidate nor the source
archive contains the private SDK/adapter bytes. Legal review remains a
separate release gate.
