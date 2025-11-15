## ADDED Requirements

### Requirement: Stadium audio preprocessing for goal music and ambiance
The system SHALL support offline stadium audio preprocessing for goal music tracks (including playlists) and the ambiance track.

#### Scenario: Preprocess single goal track
- **WHEN** the user enables the stadium effect and a single goal music track is configured
- **THEN** the system SHALL decode that track, apply the stadium effect to the effective playback window, and write the processed audio to a cache location on disk.

#### Scenario: Preprocess all tracks in a goal playlist
- **WHEN** the user enables the stadium effect and there is a goal playlist with multiple tracks
- **THEN** the system SHALL ensure each track in the playlist has a corresponding stadium-processed version (or a scheduled preprocessing job) based on its configured start offset and playback duration.

#### Scenario: Preprocess ambiance track
- **WHEN** the user has configured an ambiance track and the stadium effect is enabled
- **THEN** the system SHALL stadium-process the ambiance track as well, using parameters suitable for crowd noise, and cache the processed result.

### Requirement: Effective playback window for preprocessing
The system SHALL apply stadium preprocessing only to the effective playback window for each track, not necessarily the entire file.

#### Scenario: Limit preprocessing to practical length
- **WHEN** a track is longer than the configured maximum stadium window
- **THEN** the system SHALL only process from the configured start offset up to the window limit (e.g., goal music length, ambiance length, or a fixed upper bound like 60–120 seconds).

#### Scenario: Offset near end of track
- **WHEN** the configured start offset is close to the end of the track
- **THEN** the system SHALL clamp or adjust processing safely so that playback still works and does not crash, even if only a short segment can be processed.

### Requirement: Use cached stadium audio at playback time
The system SHALL use cached stadium-processed audio at playback time whenever available and valid.

#### Scenario: Goal playback with available stadium cache
- **WHEN** a goal is detected and a goal playlist track is selected for playback
- **AND** a valid stadium-processed version exists for that track
- **THEN** the system SHALL play from the stadium-processed audio starting at the configured offset window instead of reprocessing or using the raw file.

#### Scenario: Missing or invalid cache
- **WHEN** a goal is detected and no valid stadium-processed audio exists for the chosen track
- **THEN** the system SHALL fall back to playing raw audio for that track while logging or scheduling preprocessing for a later time.

### Requirement: Random playlist and no-repeat behavior with stadium audio
The system SHALL preserve existing random playlist selection and no-repeat behavior when using stadium-processed audio.

#### Scenario: Random selection with stadium effect
- **WHEN** a goal playlist with multiple tracks is configured and the stadium effect is enabled
- **THEN** each goal SHALL select a track at random (respecting the no-repeat-last rule) and use that track's stadium-processed audio if available.
