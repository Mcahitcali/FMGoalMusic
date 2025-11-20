use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// Represents a single team with display name and name variations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Team {
    pub display_name: String,
    pub variations: Vec<String>,
    /// Whether this team was created by the user (vs built-in)
    #[serde(default)]
    pub is_custom: bool,
    /// Whether this built-in team was modified by the user
    #[serde(default)]
    pub is_modified: bool,
}

/// Database of all teams organized by league
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamDatabase {
    #[serde(flatten)]
    leagues: HashMap<String, HashMap<String, Team>>,
}

impl TeamDatabase {
    /// Load team database from JSON file
    pub fn load() -> Result<Self, Box<dyn std::error::Error>> {
        let db_path = Self::database_path()?;

        if !db_path.exists() {
            // First run: copy embedded database to user config directory
            tracing::info!("[teams] teams.json not found in user config directory, creating from embedded default");
            let database = Self::load_embedded()?;
            database.save()?;
            return Ok(database);
        }

        // Load from user config directory
        let content = fs::read_to_string(&db_path)?;
        let database: TeamDatabase = serde_json::from_str(&content)?;
        Ok(database)
    }

    /// Load embedded default database (fallback)
    fn load_embedded() -> Result<Self, Box<dyn std::error::Error>> {
        const EMBEDDED_DB: &str = include_str!("../config/teams.json");
        let database: TeamDatabase = serde_json::from_str(EMBEDDED_DB)?;
        Ok(database)
    }

    /// Save team database to user config directory
    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let db_path = Self::database_path()?;

        // Ensure parent directory exists
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let json = serde_json::to_string_pretty(self)?;
        fs::write(&db_path, json)?;

        tracing::info!("[teams] Saved teams database to: {}", db_path.display());
        Ok(())
    }

    /// Get the path to the teams database file in user-writable config directory
    pub fn database_path() -> Result<PathBuf, Box<dyn std::error::Error>> {
        let base = dirs::config_dir().ok_or("Could not determine user config directory")?;
        // Application-specific folder
        let app_dir = base.join("FMGoalMusic");
        // Ensure directory exists
        fs::create_dir_all(&app_dir)?;
        Ok(app_dir.join("teams.json"))
    }

    /// Get the teams database path for display purposes
    pub fn database_path_display() -> String {
        Self::database_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "unknown".to_string())
    }

    /// Get list of all league names
    pub fn get_leagues(&self) -> Vec<String> {
        let mut leagues: Vec<String> = self.leagues.keys().cloned().collect();
        leagues.sort();
        leagues
    }

    /// Get all teams in a specific league
    pub fn get_teams(&self, league: &str) -> Option<Vec<(String, Team)>> {
        self.leagues.get(league).map(|teams| {
            let mut team_list: Vec<(String, Team)> = teams
                .iter()
                .map(|(key, team)| (key.clone(), team.clone()))
                .collect();
            team_list.sort_by(|a, b| a.1.display_name.cmp(&b.1.display_name));
            team_list
        })
    }

    /// Find a specific team by league and team key
    pub fn find_team(&self, league: &str, team_key: &str) -> Option<Team> {
        self.leagues
            .get(league)
            .and_then(|teams| teams.get(team_key))
            .cloned()
    }

    /// Search for a team across all leagues by display name or variation
    pub fn search_team(&self, query: &str) -> Vec<(String, String, Team)> {
        let query_lower = query.to_lowercase();
        let mut results = Vec::new();

        for (league_name, teams) in &self.leagues {
            for (team_key, team) in teams {
                // Check display name
                if team.display_name.to_lowercase().contains(&query_lower) {
                    results.push((league_name.clone(), team_key.clone(), team.clone()));
                    continue;
                }

                // Check variations
                if team
                    .variations
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query_lower))
                {
                    results.push((league_name.clone(), team_key.clone(), team.clone()));
                }
            }
        }

        results
    }

    /// Add a new league to the database
    pub fn add_league(&mut self, league_name: String) -> Result<(), String> {
        if self.leagues.contains_key(&league_name) {
            return Err(format!("League '{}' already exists", league_name));
        }

        self.leagues.insert(league_name.clone(), HashMap::new());
        tracing::info!("[teams] Added new league: {}", league_name);
        Ok(())
    }

    /// Add a new team to an existing league
    pub fn add_team(
        &mut self,
        league_name: String,
        team_key: String,
        team: Team,
    ) -> Result<(), String> {
        // Get or create league
        let teams = self
            .leagues
            .entry(league_name.clone())
            .or_insert_with(HashMap::new);

        // Check if team already exists
        if teams.contains_key(&team_key) {
            return Err(format!(
                "Team '{}' already exists in league '{}'",
                team_key, league_name
            ));
        }

        teams.insert(team_key.clone(), team.clone());
        tracing::info!(
            "[teams] Added new team: {} to league: {}",
            team.display_name,
            league_name
        );
        Ok(())
    }

    /// Check if a league exists
    pub fn has_league(&self, league_name: &str) -> bool {
        self.leagues.contains_key(league_name)
    }

    /// Check if a team exists in a league
    pub fn has_team(&self, league_name: &str, team_key: &str) -> bool {
        self.leagues
            .get(league_name)
            .map(|teams| teams.contains_key(team_key))
            .unwrap_or(false)
    }

    /// Update an existing team (for editing functionality)
    pub fn update_team(
        &mut self,
        league_name: &str,
        old_team_key: &str,
        new_team: Team,
        new_team_key: &str,
    ) -> Result<(), String> {
        // Get the league
        let teams = self
            .leagues
            .get_mut(league_name)
            .ok_or_else(|| format!("League '{}' not found", league_name))?;

        // Check if old team exists
        if !teams.contains_key(old_team_key) {
            return Err(format!(
                "Team '{}' not found in league '{}'",
                old_team_key, league_name
            ));
        }

        // If team_key changed (name changed), check new key doesn't exist
        if old_team_key != new_team_key && teams.contains_key(new_team_key) {
            return Err(format!(
                "Team '{}' already exists in league '{}'",
                new_team_key, league_name
            ));
        }

        // Remove old entry
        teams.remove(old_team_key);

        // Insert updated team with new key
        teams.insert(new_team_key.to_string(), new_team.clone());

        tracing::info!(
            "[teams] Updated team: {} -> {} in league: {}",
            old_team_key,
            new_team.display_name,
            league_name
        );
        Ok(())
    }

    /// Remove a team from a league (only custom teams should be removable)
    pub fn remove_team(&mut self, league_name: &str, team_key: &str) -> Result<(), String> {
        // Get the league
        let teams = self
            .leagues
            .get_mut(league_name)
            .ok_or_else(|| format!("League '{}' not found", league_name))?;

        // Check if team exists and is custom
        let team = teams
            .get(team_key)
            .ok_or_else(|| format!("Team '{}' not found", team_key))?;

        if !team.is_custom {
            return Err("Cannot delete built-in team. Only custom teams can be deleted.".to_string());
        }

        // Remove the team
        teams.remove(team_key);

        tracing::info!("[teams] Removed custom team: {} from league: {}", team_key, league_name);
        Ok(())
    }

    /// Restore a modified built-in team to its default state.
    ///
    /// Returns the final team key under which the restored team is stored.
    /// This may differ from the provided `team_key` when the team key was
    /// changed during editing and is being reverted back to the original
    /// default key.
    pub fn restore_team_to_default(
        &mut self,
        league_name: &str,
        team_key: &str,
    ) -> Result<String, String> {
        // Load the embedded default database
        let default_db = Self::load_embedded()
            .map_err(|e| format!("Failed to load default database: {}", e))?;

        // Get the current team from the user database
        let teams = self
            .leagues
            .get_mut(league_name)
            .ok_or_else(|| format!("League '{}' not found", league_name))?;

        let current_team = teams
            .get(team_key)
            .ok_or_else(|| format!("Team '{}' not found", team_key))?;

        // Can only restore modified built-in teams
        if current_team.is_custom {
            return Err("Cannot restore custom team. Use delete instead.".to_string());
        }

        // Find the default team and its original key in the embedded DB
        let (default_key, mut default_team) =
            if let Some(team) = default_db.find_team(league_name, team_key) {
                (team_key.to_string(), team)
            } else {
                // Fallback: match by normalized display name within the same league.
                // This helps when the key was changed during editing (e.g. different slug),
                // but the name still clearly corresponds to an existing built-in team.
                let normalize = |name: &str| {
                    let trimmed = name.trim();
                    let without_suffix = trimmed.trim_end_matches(|c: char| {
                        c.is_ascii_digit() || c == '-' || c == '_' || c.is_whitespace()
                    });
                    without_suffix.to_lowercase()
                };

                let target_name = normalize(&current_team.display_name);

                let league_teams = default_db
                    .get_teams(league_name)
                    .ok_or_else(|| {
                        format!("League '{}' not found in default database", league_name)
                    })?;

                league_teams
                    .into_iter()
                    .find(|(_, team)| normalize(&team.display_name) == target_name)
                    .ok_or_else(|| {
                        format!("Team '{}' not found in default database", team_key)
                    })?
            };

        // Replace with default version (ensuring flags are reset)
        default_team.is_modified = false;
        default_team.is_custom = false;

        // Remove current entry
        teams.remove(team_key);

        // Insert under the original default key when possible; if that key is
        // already taken by another team in this league, fall back to the
        // current key to avoid clobbering data.
        let final_key = if !teams.contains_key(&default_key) {
            default_key
        } else {
            team_key.to_string()
        };

        teams.insert(final_key.clone(), default_team);

        tracing::info!(
            "[teams] Restored team to default: {} (key -> {}) in league: {}",
            team_key,
            final_key,
            league_name
        );

        // Return the key that the restored team now uses.
        Ok(final_key)
    }

    /// Check if a team is custom (user-created)
    pub fn is_team_custom(&self, league_name: &str, team_key: &str) -> bool {
        self.find_team(league_name, team_key)
            .map(|team| team.is_custom)
            .unwrap_or(false)
    }

    /// Check if a team is modified (built-in team that was edited)
    pub fn is_team_modified(&self, league_name: &str, team_key: &str) -> bool {
        self.find_team(league_name, team_key)
            .map(|team| team.is_modified)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_embedded() {
        let db = TeamDatabase::load_embedded();
        assert!(db.is_ok());
        let db = db.unwrap();
        assert!(!db.get_leagues().is_empty());
    }

    #[test]
    fn test_get_leagues() {
        let db = TeamDatabase::load_embedded().unwrap();
        let leagues = db.get_leagues();
        assert!(leagues.contains(&"Premier League".to_string()));
        assert!(leagues.contains(&"La Liga".to_string()));
    }

    #[test]
    fn test_get_teams() {
        let db = TeamDatabase::load_embedded().unwrap();
        let teams = db.get_teams("Premier League");
        assert!(teams.is_some());
        let teams = teams.unwrap();
        assert!(!teams.is_empty());
    }

    #[test]
    fn test_find_team() {
        let db = TeamDatabase::load_embedded().unwrap();
        let team = db.find_team("Premier League", "manchester_united");
        assert!(team.is_some());
        let team = team.unwrap();
        assert_eq!(team.display_name, "Manchester United");
        assert!(!team.variations.is_empty());
    }

    #[test]
    fn test_search_team() {
        let db = TeamDatabase::load_embedded().unwrap();
        let results = db.search_team("manchester");
        assert!(!results.is_empty());
        assert!(results
            .iter()
            .any(|(_, _, t)| t.display_name.to_lowercase().contains("manchester")));
    }

    #[test]
    fn test_search_team_case_insensitive() {
        let db = TeamDatabase::load_embedded().unwrap();
        let results = db.search_team("LIVERPOOL");
        assert!(!results.is_empty());
    }
}
