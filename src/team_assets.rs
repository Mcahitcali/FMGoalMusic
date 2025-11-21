use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use dirs::config_dir;
use image::{DynamicImage, ImageFormat};
use include_dir::{include_dir, Dir};
use tracing::debug;

use crate::teams::TeamDatabase;

static EMBEDDED_TEAM_LOGOS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/assets/teams");
const BASE_LOGO_BYTES: &[u8] = include_bytes!("../assets/icons/shield.png");
const LOGO_COLORS: &[[u8; 3]] = &[
    [59, 130, 246],  // blue
    [16, 185, 129],  // teal
    [217, 70, 239],  // magenta
    [239, 68, 68],   // red
    [245, 158, 11],  // amber
    [34, 197, 94],   // green
    [168, 85, 247],  // purple
    [14, 165, 233],  // sky
    [251, 113, 133], // pink
    [250, 204, 21],  // yellow
];

/// Ensure the user config has a `teams` folder with default logos available.
/// - Copies embedded logos from `assets/teams` if they are missing.
/// - Generates colored placeholders for any teams without an embedded logo.
pub fn ensure_default_team_logos(database: &TeamDatabase) -> Result<PathBuf> {
    let logos_root = team_logo_root()?;
    let embedded_count = count_embedded_files(&EMBEDDED_TEAM_LOGOS);
    debug!("[logo] Embedded team logo files: {}", embedded_count);

    if embedded_count > 10 {
        copy_embedded_logos(&logos_root)?;
    } else {
        debug!(
            "[logo] Embedded team logo set is small ({} files) - falling back to disk assets at {}/assets/teams",
            embedded_count,
            env!("CARGO_MANIFEST_DIR"),
        );
        copy_disk_team_logos(&logos_root)?;
    }

    hydrate_placeholders(database, &logos_root)?;
    Ok(logos_root)
}

fn team_logo_root() -> Result<PathBuf> {
    let base = config_dir().ok_or_else(|| anyhow!("Could not determine user config directory"))?;
    let logos_root = base.join("FMGoalMusic").join("teams");
    fs::create_dir_all(&logos_root).with_context(|| {
        format!(
            "Failed to create team logo directory at {}",
            logos_root.display()
        )
    })?;
    Ok(logos_root)
}

fn copy_embedded_logos(dest_root: &Path) -> Result<()> {
    copy_embedded_dir(&EMBEDDED_TEAM_LOGOS, dest_root)
}

fn copy_disk_team_logos(dest_root: &Path) -> Result<()> {
    use std::fs::read_dir;

    let assets_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("teams");
    if !assets_root.exists() {
        debug!(
            "[logo] Disk assets root {} does not exist; skipping disk logo copy",
            assets_root.display()
        );
        return Ok(());
    }

    fn copy_dir(src: &Path, assets_root: &Path, dest_root: &Path) -> Result<()> {
        for entry in read_dir(src).with_context(|| {
            format!("Failed to read assets directory at {}", src.display())
        })? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                copy_dir(&path, assets_root, dest_root)?;
            } else {
                if path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.eq_ignore_ascii_case("png"))
                    != Some(true)
                {
                    continue;
                }

                let rel = path.strip_prefix(assets_root).unwrap_or(&path);
                let target_path = dest_root.join(rel);

                if let Some(parent) = target_path.parent() {
                    fs::create_dir_all(parent).with_context(|| {
                        format!(
                            "Failed to create team logo directory for {}",
                            parent.display()
                        )
                    })?;
                }

                fs::copy(&path, &target_path).with_context(|| {
                    format!(
                        "Failed to copy disk logo from {} to {}",
                        path.display(),
                        target_path.display()
                    )
                })?;
                debug!("[logo] Copied disk logo asset {}", rel.display());
            }
        }

        Ok(())
    }

    copy_dir(&assets_root, &assets_root, dest_root)
}

fn copy_embedded_dir(dir: &Dir<'_>, dest_root: &Path) -> Result<()> {
    for file in dir.files() {
        let relative_path = file.path();
        // Only process PNG logos; skip metadata like .DS_Store
        if relative_path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("png"))
            != Some(true)
        {
            continue;
        }

        let team_key = relative_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_string();
        let target_path = dest_root.join(relative_path);

        if target_path.exists() && !should_replace_existing(&target_path, &team_key) {
            continue;
        }

        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!(
                    "Failed to create team logo directory for {}",
                    parent.display()
                )
            })?;
        }

        fs::write(&target_path, file.contents()).with_context(|| {
            format!("Failed to copy embedded logo to {}", target_path.display())
        })?;
        debug!(
            "[logo] Installed embedded asset {}",
            relative_path.display()
        );
    }
    for subdir in dir.dirs() {
        copy_embedded_dir(subdir, dest_root)?;
    }
    Ok(())
}

fn count_embedded_files(dir: &Dir<'_>) -> usize {
    let mut count = dir.files().count();
    for subdir in dir.dirs() {
        count += count_embedded_files(subdir);
    }
    count
}

fn hydrate_placeholders(database: &TeamDatabase, dest_root: &Path) -> Result<()> {
    for league in database.get_leagues() {
        if let Some(teams) = database.get_teams(&league) {
            for (team_key, _) in teams {
                let logo_path = dest_root.join(&league).join(format!("{team_key}.png"));
                if logo_path.exists() {
                    continue;
                }

                if let Some(parent) = logo_path.parent() {
                    fs::create_dir_all(parent).with_context(|| {
                        format!("Failed to create league folder at {}", parent.display())
                    })?;
                }

                let logo_bytes = generate_placeholder_logo(&team_key).with_context(|| {
                    format!("Failed to generate placeholder logo for {}", team_key)
                })?;

                fs::write(&logo_path, logo_bytes).with_context(|| {
                    format!(
                        "Failed to write placeholder logo to {}",
                        logo_path.display()
                    )
                })?;
                debug!(
                    "[logo] Created placeholder logo for {} ({})",
                    team_key, league
                );
            }
        }
    }

    Ok(())
}

fn generate_placeholder_logo(team_key: &str) -> Result<Vec<u8>> {
    let mut image = image::load_from_memory(BASE_LOGO_BYTES)
        .context("Failed to load embedded base shield icon")?
        .to_rgba8();
    let color = color_for_key(team_key);

    for pixel in image.pixels_mut() {
        if pixel[3] == 0 {
            continue;
        }
        pixel[0] = color[0];
        pixel[1] = color[1];
        pixel[2] = color[2];
    }

    let mut buffer = Vec::new();
    DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut buffer), ImageFormat::Png)
        .context("Failed to encode placeholder logo")?;

    Ok(buffer)
}

fn color_for_key(team_key: &str) -> [u8; 3] {
    let mut hasher = DefaultHasher::new();
    team_key.hash(&mut hasher);
    let idx = (hasher.finish() as usize) % LOGO_COLORS.len();
    LOGO_COLORS[idx]
}

fn should_replace_existing(path: &Path, team_key: &str) -> bool {
    match generate_placeholder_logo(team_key)
        .and_then(|expected| fs::read(path).map(|actual| (expected, actual)).map_err(Into::into))
    {
        Ok((expected, actual)) => expected == actual,
        Err(err) => {
            debug!(
                "[logo] Skipping placeholder detection for {}: {err:#}",
                path.display()
            );
            false
        }
    }
}
