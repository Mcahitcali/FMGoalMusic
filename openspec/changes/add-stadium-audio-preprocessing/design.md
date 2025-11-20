## Context

FMGoalMusic currently plays goal music and optional ambiance without any additional processing besides volume and fade. Users want the goal celebration to sound like it is coming from stadium speakers, not as a dry track.

We also recently added support for multi-song goal playlists with random selection and a no-repeat rule, and users may select long tracks. Stadium effects must work well in this multi-track context and must not introduce runtime performance problems.

## Goals
- Apply a high-quality stadium-like effect (reverb/room + EQ) to goal music and ambiance.
- Perform heavy processing offline (preprocessing) and reuse results during goal detection.
- Support per-track start offsets so users can start playback from the most impactful part of a song.
- Ensure multi-track playlists and ambiance remain responsive and reliable.

## Non-Goals
- Real-time, fully parametric DSP editor inside the GUI.
- Perfect physical simulation of a specific stadium (approximate stadium feel is sufficient).

## Decisions

### D1: Offline preprocessing instead of fully real-time effect
We will preprocess audio into a stadium-processed version when tracks are added or settings change. At playback time we only stream the preprocessed audio. This avoids heavy DSP work in the hot detection loop and simplifies runtime code.

### D2: Process only the effective playback window
Instead of processing entire files, we will:
- Use the per-track start offset as the beginning of the processing window.
- Process up to a maximum length derived from:
  - Configured goal music and ambiance length limits, and
  - A hard upper bound (e.g., 60–120 seconds) to keep preprocessing time reasonable even for very long tracks.
This matches real usage where goal music rarely plays in full.

### D3: Separate pipelines for goal music and ambiance
Goal music and ambiance will both be preprocessed with stadium effects, but with potentially different parameters:
- Goal music: more pronounced room/reverb + EQ to feel like a stadium PA.
- Ambiance: lighter processing (to avoid "reverb on reverb" muddiness) but still coherent with the music.

### D4: Caching strategy
We will write processed audio to disk under a deterministic cache key built from:
- Source file canonical path and last modification time (or hash of contents).
- Stadium effect parameters (including whether goal or ambiance profile is used).
- Per-track start offset and effective window length.

If the cache is missing or invalidated, we recompute. If preprocessing fails, we log and fall back to raw audio.

## Risks / Trade-offs

- **Risk: Preprocessing latency for long files**
  - Mitigation: Limit processed duration, perform preprocessing in a background task, and allow playback using raw audio if preprocessing is not ready yet.

- **Risk: Audio quality / muddiness when both music and ambiance are processed**
  - Mitigation: Use different parameter sets for music vs ambiance; constrain reverb decay and wet level for ambiance.

- **Risk: Disk usage growth from cached files**
  - Mitigation: Store cache under a dedicated directory and keep files bounded by processed window length; consider a simple LRU or size cap in a follow-up change if needed.

## Migration Plan

- New config fields will have sensible defaults and will be optional, so existing configs load unchanged.
- When stadium effect is disabled, behavior remains identical to current playback.
- When enabled for the first time, preprocessing will run lazily as needed; until ready, raw audio is used, so there is no hard dependency on preprocessing completion.

## Open Questions
- Exact effect design (choice of DSP primitives, decay times, EQ curves) will be refined during implementation and may benefit from listening tests.
- Whether to expose any "intensity" control in the GUI or keep a single stadium profile for V1.
