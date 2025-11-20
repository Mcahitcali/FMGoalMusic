## 1. Planning & Design
- [ ] 1.1 Review existing audio pipeline (AudioManager, detection loop, playlist logic) and document integration points.
- [ ] 1.2 Finalize stadium effect design (type of processing: e.g., reverb/room simulation + EQ; preprocessing window length; cache strategy).

## 2. Data & Config Model
- [ ] 2.1 Extend `Config` and `AppState` to support:
  - [ ] 2.1.1 Global stadium effect enable/disable flag.
  - [ ] 2.1.2 Per-goal-track start offset (e.g., milliseconds or mm:ss) used when playback begins.
  - [ ] 2.1.3 Any identifiers/keys needed to locate cached preprocessed audio for tracks and ambiance.
- [ ] 2.2 Ensure backward compatibility: existing configs without stadium fields continue to load and behave as today.

## 3. Preprocessing Pipeline
- [ ] 3.1 Implement a reusable audio preprocessing module (e.g., `audio::stadium_preprocess`):
  - [ ] 3.1.1 Decode source audio into a processable PCM representation.
  - [ ] 3.1.2 Apply stadium effect to the effective playback window:
    - From configured per-track start offset.
    - Up to a configured maximum duration (e.g., max(goal_music_length, ambiance_length, or an upper bound like 60–120s)), not necessarily full file length.
  - [ ] 3.1.3 Write processed audio to a cache location on disk.
- [ ] 3.2 Design a stable cache key scheme based on:
  - Source file path + last modified time (or content hash).
  - Stadium effect parameters.
  - Start offset.
- [ ] 3.3 Add error handling and logging for preprocessing failures without breaking goal detection.

## 4. Integration with Goal Music & Ambiance
- [ ] 4.1 Integrate preprocessing into the goal music pipeline:
  - [ ] 4.1.1 For each track in the goal playlist, ensure stadium preprocessing can be triggered/updated when:
    - Track is added/removed.
    - Track path changes.
    - Stadium effect settings or start offset change.
  - [ ] 4.1.2 At detection time, select the preprocessed version of the chosen playlist track if available; otherwise fall back to raw audio.
- [ ] 4.2 Integrate preprocessing into the ambiance pipeline:
  - [ ] 4.2.1 Allow ambiance track to also be preprocessed with a stadium variant (possibly with different effect parameters from goal music).
  - [ ] 4.2.2 Use preprocessed ambiance if available while preserving current volume and fade behavior.
- [ ] 4.3 Ensure existing random playlist & no-repeat logic continues to work unchanged on top of the new audio sources.

## 5. GUI & UX
- [ ] 5.1 Add a stadium effect control to the GUI (e.g., in Library or Settings):
  - [ ] 5.1.1 Global toggle for stadium effect (On/Off).
  - [ ] 5.1.2 Optional: small description that this applies a stadium-like effect to goal music and ambiance.
- [ ] 5.2 Add per-track start offset UI for goal music tracks in the Library:
  - [ ] 5.2.1 User can pick start time (e.g., via mm:ss input or slider) for each track.
  - [ ] 5.2.2 UX ensures invalid offsets (beyond track length) are clamped or corrected.
- [ ] 5.3 Show lightweight status for stadium preprocessing (e.g., per-track icon or text indicating pending / done / error).

## 6. Testing & Validation
- [ ] 6.1 Unit tests for preprocessing module (effect application + cache key generation).
- [ ] 6.2 Tests for config/state serialization with new fields.
- [ ] 6.3 Manual test checklist:
  - [ ] 6.3.1 Single goal track with stadium effect enabled: verify sound has stadium character and start offset is respected.
  - [ ] 6.3.2 Multi-track playlist: verify all tracks play with stadium effect, random selection + no-repeat behavior remain correct.
  - [ ] 6.3.3 Ambiance enabled + stadium effect: both goal music and ambiance feel cohesive (not overly muddy), and volume controls still work.
  - [ ] 6.3.4 Start offset near end of track: goal music still plays (clamped/handled) and preprocessing does not crash.
  - [ ] 6.3.5 Very long tracks: preprocessing only handles the configured maximum window; app remains responsive.
- [ ] 6.4 Run `cargo fmt`, `cargo clippy --all-targets --all-features`, and `cargo test` before opening PR.
