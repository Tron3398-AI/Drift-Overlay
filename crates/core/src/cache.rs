use crate::models::PlayerProfile;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq)]
pub struct CachedProfileResult {
    pub profile: PlayerProfile,
    pub is_stale: bool,
}

#[derive(Debug, Error)]
pub enum CacheError {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Time(#[from] chrono::ParseError),
}

pub struct StatsCache {
    conn: Connection,
}

impl StatsCache {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CacheError> {
        let conn = Connection::open(path)?;
        let cache = Self { conn };
        cache.init()?;
        Ok(cache)
    }

    pub fn in_memory() -> Result<Self, CacheError> {
        let conn = Connection::open_in_memory()?;
        let cache = Self { conn };
        cache.init()?;
        Ok(cache)
    }

    fn init(&self) -> Result<(), CacheError> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS cached_players (
                uuid TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                payload TEXT NOT NULL,
                fetched_at TEXT NOT NULL,
                expires_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS name_mappings (
                name_lower TEXT PRIMARY KEY,
                uuid TEXT NOT NULL,
                expires_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS player_notes (
                name_lower TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                note TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )?;
        Ok(())
    }

    pub fn cached_profile(
        &self,
        uuid: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<CachedProfileResult>, CacheError> {
        let row = self
            .conn
            .query_row(
                "SELECT payload, expires_at FROM cached_players WHERE uuid = ?1 LIMIT 1",
                params![uuid.to_lowercase()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((payload, expires_at)) = row else {
            return Ok(None);
        };
        let profile = serde_json::from_str(&payload)?;
        let expires_at = DateTime::parse_from_rfc3339(&expires_at)?.with_timezone(&Utc);
        Ok(Some(CachedProfileResult {
            profile,
            is_stale: expires_at <= now,
        }))
    }

    pub fn save_profile(&self, profile: &PlayerProfile) -> Result<(), CacheError> {
        // Hypixel asks lobby-stat tools to cache player data for hours or days.
        // Session totals are parsed locally, so a six-hour public-profile cache
        // protects the API quota without delaying Drift's live game results.
        self.save_profile_with_lifetime(profile, Duration::hours(6))
    }

    pub fn save_profile_with_lifetime(
        &self,
        profile: &PlayerProfile,
        lifetime: Duration,
    ) -> Result<(), CacheError> {
        let payload = serde_json::to_string(profile)?;
        let expires_at = profile.fetched_at + lifetime;
        self.conn.execute(
            "INSERT INTO cached_players (uuid, name, payload, fetched_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(uuid) DO UPDATE SET
                name = excluded.name,
                payload = excluded.payload,
                fetched_at = excluded.fetched_at,
                expires_at = excluded.expires_at",
            params![
                profile.uuid.to_lowercase(),
                profile.name,
                payload,
                profile.fetched_at.to_rfc3339(),
                expires_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn cached_uuid(
        &self,
        username: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, CacheError> {
        self.conn
            .query_row(
                "SELECT uuid FROM name_mappings WHERE name_lower = ?1 AND expires_at > ?2 LIMIT 1",
                params![username.to_lowercase(), now.to_rfc3339()],
                |row| row.get(0),
            )
            .optional()
            .map_err(CacheError::from)
    }

    pub fn save_uuid(&self, uuid: &str, username: &str) -> Result<(), CacheError> {
        self.save_uuid_with_lifetime(uuid, username, Duration::days(7))
    }

    pub fn save_uuid_with_lifetime(
        &self,
        uuid: &str,
        username: &str,
        lifetime: Duration,
    ) -> Result<(), CacheError> {
        let expires_at = Utc::now() + lifetime;
        self.conn.execute(
            "INSERT INTO name_mappings (name_lower, uuid, expires_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(name_lower) DO UPDATE SET uuid = excluded.uuid, expires_at = excluded.expires_at",
            params![username.to_lowercase(), uuid.to_lowercase(), expires_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn player_note(&self, username: &str) -> Result<Option<String>, CacheError> {
        self.conn
            .query_row(
                "SELECT note FROM player_notes WHERE name_lower = ?1 LIMIT 1",
                params![username.to_lowercase()],
                |row| row.get(0),
            )
            .optional()
            .map_err(CacheError::from)
    }

    pub fn save_player_note(&self, username: &str, note: &str) -> Result<(), CacheError> {
        let note = note.trim();
        if note.is_empty() {
            self.conn.execute(
                "DELETE FROM player_notes WHERE name_lower = ?1",
                params![username.to_lowercase()],
            )?;
            return Ok(());
        }

        self.conn.execute(
            "INSERT INTO player_notes (name_lower, display_name, note, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(name_lower) DO UPDATE SET
                display_name = excluded.display_name,
                note = excluded.note,
                updated_at = excluded.updated_at",
            params![
                username.to_lowercase(),
                username,
                note,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BedWarsMode, BedWarsStats, PlayerProfile};
    use chrono::TimeZone;
    use std::collections::HashMap;

    fn fixture_profile(fetched_at: DateTime<Utc>) -> PlayerProfile {
        let mut modes = HashMap::new();
        modes.insert(
            BedWarsMode::Overall,
            BedWarsStats {
                wins: 1,
                ..Default::default()
            },
        );
        PlayerProfile {
            uuid: "abc123".into(),
            name: "CachedPlayer".into(),
            rank: "NONE".into(),
            bed_wars_stars: 5,
            network_level: 2.0,
            modes,
            fetched_at,
        }
    }

    #[test]
    fn profile_and_name_caches_round_trip() {
        let store = StatsCache::in_memory().unwrap();
        let fetched_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let profile = fixture_profile(fetched_at);
        store.save_profile(&profile).unwrap();
        assert_eq!(
            store
                .cached_profile("abc123", fetched_at)
                .unwrap()
                .unwrap()
                .profile,
            profile
        );
        store.save_uuid("abc123", "CachedPlayer").unwrap();
        assert_eq!(
            store.cached_uuid("cachedplayer", Utc::now()).unwrap(),
            Some("abc123".into())
        );
    }

    #[test]
    fn profile_cache_reports_stale_after_ttl() {
        let store = StatsCache::in_memory().unwrap();
        let fetched_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let profile = fixture_profile(fetched_at);
        store
            .save_profile_with_lifetime(&profile, Duration::hours(6))
            .unwrap();
        assert!(
            !store
                .cached_profile("ABC123", fetched_at + Duration::hours(1))
                .unwrap()
                .unwrap()
                .is_stale
        );
        assert!(
            store
                .cached_profile("abc123", fetched_at + Duration::hours(7))
                .unwrap()
                .unwrap()
                .is_stale
        );
    }

    #[test]
    fn default_profile_cache_expires_after_six_hours() {
        let store = StatsCache::in_memory().unwrap();
        let fetched_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let profile = fixture_profile(fetched_at);
        store.save_profile(&profile).unwrap();

        assert!(
            !store
                .cached_profile("abc123", fetched_at + Duration::hours(5))
                .unwrap()
                .unwrap()
                .is_stale
        );
        assert!(
            store
                .cached_profile("abc123", fetched_at + Duration::hours(7))
                .unwrap()
                .unwrap()
                .is_stale
        );
    }

    #[test]
    fn uuid_cache_expires() {
        let store = StatsCache::in_memory().unwrap();
        store
            .save_uuid_with_lifetime("abc123", "CachedPlayer", Duration::seconds(-1))
            .unwrap();
        assert_eq!(store.cached_uuid("CachedPlayer", Utc::now()).unwrap(), None);
    }

    #[test]
    fn player_notes_are_case_insensitive_and_empty_text_deletes() {
        let store = StatsCache::in_memory().unwrap();
        store
            .save_player_note("CachedPlayer", "  Strong doubles teammate.  ")
            .unwrap();
        assert_eq!(
            store.player_note("cachedplayer").unwrap(),
            Some("Strong doubles teammate.".into())
        );

        store.save_player_note("CACHEDPLAYER", "  ").unwrap();
        assert_eq!(store.player_note("CachedPlayer").unwrap(), None);
    }
}
