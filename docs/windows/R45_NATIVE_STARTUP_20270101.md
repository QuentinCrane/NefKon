# Windows native r45 QA

Common source baseline: `c683079c53cf14499e7c00102a174021c4930d56f279ed11608c7ad096b7d153` (`codex/macos-r44`). Product code unchanged in this Windows topic; it adds a repeatable isolated native-Windows startup regression.

## Reproduce

```powershell
pwsh -File scripts/windows/check-native-startup.ps1 `
  -Executable <path-to-nefkon.exe> -Sample <local-copied-NEF> `
  -EvidenceDirectory <new-empty-output-path> -Rounds 3 -Layout workshop
```

The script copies only the explicitly selected sample, uses separate settings profiles, captures the actual executable at 1280×720/125%, verifies exactly one accepted clear preview, source and executable hashes, and records DWM round-corner readback, per-phase timing and sampled process memory. It never changes system DPI or clicks the physical desktop. It refuses to overwrite existing evidence and does not touch the live gallery or recipe. Use only a locally authorized fixture, and retain evidence locally.

## Physical Windows verification

Final r44 x64 portable archive (no SDK/weights/cache): SHA-256 `d2c9ed1654f98bd6b65859adb8755285d76280fb7648c0ffc27ff89ea9e5cce3`, 17,243,581 bytes. Exact executable SHA `B7939FE811820F54CB94748654781CE191BB538BD16DD827EEDDB5C6D1BEA2FE`. Release workspace 486 passed/0 failed/57 ignored; strict Clippy passed. Actual package captures in both layouts at 1280×720, 1600×900 and 2000×1280; all sizes exact and original synthetic SHA unchanged.

Real Z30 RAW (DSC_4301.NEF) three ordinary cold-process launches, Windows 125%, Workshop layout, DX12 default, Android Rust compilation concurrently running. First ready frame 1160/1082/1120 ms (median 1120); application creator entered 834/767/801 ms; workspace creation 2/1/1 ms; capture-and-exit 2043/1416/1468 ms; sampled working set 422.39/406.48/427.73 MiB. DWM corner preference accepted and read back `Some(true)` in all three. Original and copy SHA unchanged. This is a small concurrent-workload observation, not a statistically controlled speed comparison. Most elapsed time precedes the app creator (graphics/device/window initialization), rather than workspace building; do not change the graphics backend solely from this sample. Native Snap hover/click, multi-monitor DPI and physical mouse/keyboard remain untested in this run.
