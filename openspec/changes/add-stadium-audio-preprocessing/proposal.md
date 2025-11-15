# Change: Stadium audio preprocessing for goal music & ambiance

## Why
Users want the goal celebration audio to feel like it is played from stadium speakers, not just a dry music track over the game audio. Today, goal music and ambiance are played as-is. Adding a high-quality stadium effect (reverb/room character, EQ) as an offline preprocessing step will significantly improve immersion while keeping runtime overhead low.

Additionally, users can now select multiple goal tracks as a random playlist. Any stadium effect must apply consistently to all tracks in the playlist and to the optional ambiance track.

## What Changes
- Add a new offline stadium audio preprocessing pipeline for:
  - Goal music tracks (including multi-song playlists)
  - Goal ambiance track (crowd/ambience audio)
- Allow the user to choose the start point (minute/second) inside each goal track from which playback should begin.
  - Stadium preprocessing will only be applied to the effective playback window (from chosen start offset forward), not necessarily the entire file.
- Cache preprocessed audio on disk so that stadium processing is performed once per source + settings, and reused on subsequent runs.
- Extend configuration and state to track per-track stadium preprocessing status, cache keys, and start offsets.
- Extend GUI to:
  - Enable/disable the stadium effect globally.
  - Configure per-track start offset for both goal music and ambiance.
  - Show basic feedback when stadium preprocessing is running or completed for a track.
- Ensure the detection & playback pipeline:
  - Uses preprocessed audio when the stadium effect is enabled and available.
  - Falls back gracefully to raw audio if preprocessing is missing or fails.

## Impact
- Affected specs / capabilities (deltas to be added under `specs/`):
  - `audio` (new capability): stadium audio preprocessing, caching, and playback behavior for goal music and ambiance.
  - `gui` (existing GUI capability): controls for enabling stadium effect and selecting per-track start offsets.
- Affected code (high level):
  - Audio loading & playback (`src/audio.rs`, detection loop in `src/gui/controller.rs`).
  - State & config (`src/state/app_state.rs`, `src/config.rs`).
  - GUI (`src/gui/view.rs`) for new controls and status display.
- Performance & UX:
  - Preprocessing is offline / background to avoid blocking goal detection.
  - Runtime playback overhead remains similar to current behavior, reading preprocessed audio instead of raw files where possible.
