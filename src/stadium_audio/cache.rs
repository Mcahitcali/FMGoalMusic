/// Cache management for stadium-processed audio files
use std::fs;
use std::path::PathBuf;
use parking_lot::Mutex;

/// Cached stadium-processed audio directory path to avoid repeated resolution
static STADIUM_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Get or create the stadium cache directory
pub fn get_stadium_dir() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut cache = STADIUM_DIR.lock();

    if let Some(ref path) = *cache {
        return Ok(path.clone());
    }

    let base = dirs::data_dir().ok_or("Could not determine user data directory")?;
    let app_dir = base.join("FMGoalMusic");
    let stadium_dir = app_dir.join("stadium_cache");
    fs::create_dir_all(&stadium_dir)?;

    *cache = Some(stadium_dir.clone());
    Ok(stadium_dir)
}
