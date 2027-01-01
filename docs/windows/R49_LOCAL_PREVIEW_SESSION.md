# Windows r49 local SDK preview sessions

This note records Windows validation of the optional local vendor-neutral preview protocol v3. The licensed SDK runtime and the owner's locally authorized adapter source/executable remain local. The ordinary public package is SDK-free; v1 and v2 adapters retain normal one-shot compatibility.

Preview workers use one isolated source and ICC, fixed preview edge and a single in-flight monotonic request. The adapter publishes a complete NFRGB16 file and then acknowledges the ID; diagnostics stay separate from protocol output. The local implementation currently accepts only the verified Z30 camera family with EV and simple white-balance temperature/tint, not an arbitrary native control. Changes to option keysets or WB mode open a fresh session. Some images change the admissible Kelvin range after an earlier request; if a reused session rejects the new request before creating output, it retries once on a clean session. Unexpected model, complex controls, errors or mismatched source are not treated as successful rendering. The host uses the existing one-shot path where appropriate. Idle/EOF closes the session. Full-resolution exports remain on the existing exact one-shot path.

Three real copied Z30 RAWs, seven ordered requests per image (EV, WB/Kelvin/tint, return to earlier values and default controls), 2048×1365 RGB16, same sRGB target: all 21 complete output files were byte-identical to v1/v2 reference results. All original copies retained their hashes, and all three idle sessions exited successfully. Median adapter wall timings measured with actual process request/output (not monitor photon latency):

| Condition | One-shot v1/v2 | Persistent v3 |
| --- | ---: | ---: |
| Six hot EV requests | 2202.1 ms | 732.2 ms |
| Six WB/Kelvin/tint requests, including safe clean-session retries | 2035.1 ms | 809.6 ms |
| All 21 requests including initial loads/reset | 2078.2 ms | 1385.9 ms |

The earlier same-process SDK probe independently found 5/5 exact RGB16 vectors and 46.0% median hot EV improvement. Native SDK files must be colocated with the executable; changing only the working directory did not work. Timings are local measurements, not Lightroom comparison or a claim that exact SDK output is 60 fps. Explicit approximate interaction feedback is separate from the verified final rendering. See the shared host protocol for exact registration requirements; owners may build and enroll their own authorized adapter via the existing Build-Local-Provider.ps1 script, and should retain the preceding compatible adapter as rollback.
