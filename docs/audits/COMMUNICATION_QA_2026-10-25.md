# Communication QA — 2026-10-25

## Fix verification

Both screen-sharing failures described below have been fixed and re-tested.

- Preserve the selected screen source across first media-session registration and replay sharing state to newly connected peers. Clear it when the call ends.
- Read reliable media frames in a dedicated, bounded reader task. Audio timers no longer cancel partially completed length-prefixed reads and desynchronize video/control packets. The reader is aborted when its owner is dropped.
- Open the camera lazily, only for camera video or a screen-sharing camera overlay.
- Added a deterministic partial-frame cancellation regression test.

Final validation: **121 unit/integration tests and 4 documentation tests passed**, including both screen-sharing scenarios, shared-media controls, chat recreation, the voice-call flow and the network tests. One live GitHub updater test was excluded. `cargo check -p glyph-messenger --offline --locked` passed. Changed Rust files pass rustfmt and diff whitespace checks; whole-workspace formatting still reports unrelated existing differences.

Final log: `target/communication-fix-validation.log`. The original failures and their reproduction are retained below as the pre-fix baseline. Actual file playback/perceptual synchronization and visual UI acceptance remain outside this verification.

## Original baseline

Tested the current working tree on Windows using isolated temporary profiles and two real local iroh peers. Existing user chats were not touched. This is automated session/media testing, not a completed visual UI acceptance test.

## Results

| Area | Result | Evidence and limits |
| --- | --- | --- |
| Direct chat creation, deletion, recreation | PASS | New integration test observes ChatOpened, deletion from chat projection, and recreation with the same domain identity. |
| Message deletion | PASS | Existing store test deletes chat and associated messages; presence updates do not resurrect a deleted chat. |
| P2P secret messaging | PASS | Existing two-peer integration test. |
| Voice call | PASS | Existing two-peer test covers outgoing/incoming, acceptance, Active, mute, hangup and Idle on both peers. Audible end-to-end quality was not assessed. |
| Screen sharing immediately after Active | FAIL | Remote peer does not receive ScreenShareChanged(active=true) within 30 seconds. |
| Screen sharing after media readiness | FAIL | After both peers emit CallStats, remote peer receives the sharing notification but no decoded video frame within 30 seconds. |
| Shared-media session and controls | PASS | Invitation, acceptance, Play, Pause, Seek, Stop, playlist/hash/position delivery and session termination. Uses metadata-only track; actual file playback and perceptual synchronization are not covered. |
| Media primitives | PASS | 37 existing tests, including audio devices, codecs, filters, capture frame size and video encode/decode. Some tests allow synthetic capture or optional decoder output, so they do not establish end-to-end video correctness. |

## Screen-sharing findings

1. Early enable has a likely startup race: `CallPhase::Active` is emitted before the media connection is established. `set_screen_sharing` sends state only to current sessions; first-session initialization resets `source_type` to Camera and `video_active` to the call's original video capability. The failed test starts an audio call, then enables sharing immediately after Active.
2. Waiting for actual media statistics avoids the missing notification, but still yields no decoded frame. Root cause of this separate video-path failure is not established. Logs include H264 Media Foundation initialization and DirectShow camera buffer overflow/frame-drop warnings.

Relevant implementation: `crates/glyph-net/src/call.rs`, `crates/glyph-net/src/call/media.rs`, `crates/glyph-media/src/video.rs`.

## Validation

- `glyph`: 33 passed; live GitHub updater test excluded.
- `glyph-core` existing unit/integration tests: 16 passed with network access.
- `glyph-store`: 11 passed.
- `glyph-media`: 37 passed.
- `glyph-domain`: 12 passed.
- New `communication_smoke`: 1 passed, 2 failed. Total across these suites: 110 passed, 2 failed, 1 excluded.
- `cargo check -p glyph-messenger --offline --locked`: passed.
- `cargo fmt --all --check`: failed on pre-existing formatting differences across the working tree. New test passes standalone rustfmt check.

The restricted initial run failed to create profile keys under the default temporary directory and could not connect peers. Moving TEMP/TMP under the workspace resolved key creation; granting network access resolved the existing peer tests. Those environment failures are not counted as product regressions.

## Reproduction (PowerShell)

```powershell
New-Item -ItemType Directory -Force target/qa-temp | Out-Null
$env:TEMP = 'D:\glyph\target\qa-temp'
$env:TMP = $env:TEMP
cargo test -p glyph-core --test communication_smoke --offline --locked -- --test-threads=1
```

Run with network access. Original captured output: `target/communication-smoke.log` (ignored build artifact). This command now passes after the fixes above.
