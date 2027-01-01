# R79: Bounded Windows atomic publication retry

Product commit f8b2480053ce309f0f9218520f70c19d8ca0a70f69bc469ab6e9f2ef96e561e0.

A Windows reader may allow read/write sharing but omit delete sharing, blocking replacement of a previously saved file. Actual old public recipe and preference APIs both reproduced access-denied failures with such a real handle. This does not mean all access denials are temporary.

The shared private atomic-publish helper retains the already-synced temporary file, retries on Windows sharing/lock/access-denial errors only, and uses four bounded delays (4, 8, 16, 32 milliseconds). The caller holds the existing separate write lock; each retry rechecks the original snapshot, folder and referenced raster assets when applicable. An absent target remains no-clobber; genuine simultaneous editors, changed snapshots and persistent denial still fail without overwriting data. No permission or operating system settings change. Unix does not sleep/retry.

Actual Windows release:
- 4 focused tests passed: real handle release, external write during waiting, permanent denial and no-clobber collision. Verified the temporary file was cleaned and prior bytes stayed intact.
- Public recipe/preference calls, 5 paired short-release cases each and 5 paired permanent denial cases each: all 20 validated. The 20ms scheduled release recovered in 35.85–38.73ms total; permanent denial returned after 69.09–73.09ms (sleep scheduling and I/O included). Original photo bytes and unrelated preferences were preserved.
- Entire release workspace 559 passed, 0 failed, 73 ignored; strict all-target Clippy passed.
- No recipe schema or SDK/model changes. Shared code compiles on Windows; Mac physical behavior not tested. Non-Windows retry policy unchanged; Android integration is independently tracked.

Actual application comparison with the same copied Z30 RAW, isolated profiles and real UI exposure increment: the test held a read/write-shared handle without delete sharing until 30ms after the application's real temporary save file was created. R78 left the recipe at EV 0.75 and required an explicit close/retry. R79 automatically persisted EV 0.76 with no manual retry, exited normally, and preserved the original source hash. The test does not claim that all filesystem denials recover.
