## ADDED Requirements

### Requirement: Stadium effect controls in GUI
The system SHALL allow the user to enable or disable a stadium audio effect that applies to goal music and ambiance playback.

#### Scenario: Enable stadium effect
- **WHEN** the user toggles the stadium effect setting to ON
- **THEN** subsequent goal detections SHALL use stadium-processed audio (if available) for both goal music and ambiance
- **AND** the system SHALL fall back to raw audio if preprocessing is not yet complete or fails.

#### Scenario: Disable stadium effect
- **WHEN** the user toggles the stadium effect setting to OFF
- **THEN** goal music and ambiance SHALL be played without additional stadium processing, preserving current behavior.

### Requirement: Per-track start offset configuration
The system SHALL allow the user to specify a start offset inside each goal music track, indicating from which point playback should begin.

#### Scenario: Configure start offset for a single track
- **WHEN** the user sets a start offset (e.g., mm:ss) for a goal music track in the Library
- **THEN** the next time a goal causes that track to play, playback SHALL begin from the configured offset (or a clamped value if the offset exceeds the track length).

#### Scenario: Configure start offsets for a playlist
- **WHEN** the user has a goal playlist with multiple tracks and configures different start offsets per track
- **THEN** on each goal, when a track is randomly selected from the playlist, playback SHALL begin from that track's configured offset.

### Requirement: Stadium preprocessing status feedback
The system SHOULD provide lightweight feedback in the GUI about stadium preprocessing status for goal tracks and ambiance.

#### Scenario: Show preprocessing completion
- **WHEN** stadium preprocessing for a track completes successfully
- **THEN** the GUI SHOULD indicate that the stadium effect is ready for that track (e.g., via an icon or label).

#### Scenario: Show preprocessing failure or pending state
- **WHEN** stadium preprocessing is still running or has failed for a track
- **THEN** the GUI SHOULD indicate that stadium audio is pending or unavailable, and the system SHALL continue to use raw audio for that track.
