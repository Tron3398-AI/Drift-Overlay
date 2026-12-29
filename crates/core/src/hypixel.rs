use crate::calculator::BedWarsCalculator;
use crate::models::{BedWarsMode, BedWarsStats, PlayerProfile};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum HypixelApiError {
    #[error("The Hypixel API key is invalid or no longer active.")]
    InvalidApiKey,
    #[error("Hypixel's request limit was reached. Try again in {retry_after:.0} seconds.")]
    RateLimited { retry_after: f64 },
    #[error("No public Minecraft profile was found.")]
    PlayerNotFound,
    #[error("Minecraft usernames must contain 1–16 letters, numbers, or underscores.")]
    InvalidUsername,
    #[error("The stats service returned data in an unexpected format.")]
    InvalidResponse,
    #[error("The stats service is temporarily unavailable (HTTP {0}).")]
    ServerError(u16),
    #[error("{0}")]
    Transport(String),
}

pub struct HypixelPlayerParser;

impl HypixelPlayerParser {
    pub fn parse(data: &[u8]) -> Result<PlayerProfile, HypixelApiError> {
        Self::parse_with_fetched_at(data, Utc::now())
    }

    pub fn parse_with_fetched_at(
        data: &[u8],
        fetched_at: DateTime<Utc>,
    ) -> Result<PlayerProfile, HypixelApiError> {
        let root: Value =
            serde_json::from_slice(data).map_err(|_| HypixelApiError::InvalidResponse)?;
        if root.get("success").and_then(Value::as_bool) != Some(true) {
            return Err(HypixelApiError::InvalidResponse);
        }
        let Some(player) = root.get("player") else {
            return Err(HypixelApiError::PlayerNotFound);
        };
        if player.is_null() {
            return Err(HypixelApiError::PlayerNotFound);
        }
        let player = player.as_object().ok_or(HypixelApiError::InvalidResponse)?;
        let uuid = player
            .get("uuid")
            .and_then(Value::as_str)
            .ok_or(HypixelApiError::InvalidResponse)?
            .to_string();
        let name = player
            .get("displayname")
            .and_then(Value::as_str)
            .ok_or(HypixelApiError::InvalidResponse)?
            .to_string();
        let empty = serde_json::Map::new();
        let achievements = player
            .get("achievements")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let all_stats = player
            .get("stats")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let bed_wars = all_stats
            .get("Bedwars")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let stars = integer(achievements.get("bedwars_level"));
        let network_experience = number(player.get("networkExp"));

        let mut modes = HashMap::new();
        modes.insert(BedWarsMode::Overall, stats_from(bed_wars, ""));
        modes.insert(BedWarsMode::Solo, stats_from(bed_wars, "eight_one_"));
        modes.insert(BedWarsMode::Doubles, stats_from(bed_wars, "eight_two_"));
        modes.insert(BedWarsMode::Threes, stats_from(bed_wars, "four_three_"));
        modes.insert(BedWarsMode::Fours, stats_from(bed_wars, "four_four_"));
        modes.insert(BedWarsMode::FourVFour, stats_from(bed_wars, "two_four_"));

        Ok(PlayerProfile {
            uuid,
            name,
            rank: display_rank(&Value::Object(player.clone())),
            bed_wars_stars: stars,
            network_level: BedWarsCalculator::network_level(network_experience),
            modes,
            fetched_at,
        })
    }
}

fn stats_from(dictionary: &serde_json::Map<String, Value>, prefix: &str) -> BedWarsStats {
    BedWarsStats {
        kills: integer(dictionary.get(&format!("{prefix}kills_bedwars"))),
        deaths: integer(dictionary.get(&format!("{prefix}deaths_bedwars"))),
        final_kills: integer(dictionary.get(&format!("{prefix}final_kills_bedwars"))),
        final_deaths: integer(dictionary.get(&format!("{prefix}final_deaths_bedwars"))),
        wins: integer(dictionary.get(&format!("{prefix}wins_bedwars"))),
        losses: integer(dictionary.get(&format!("{prefix}losses_bedwars"))),
        beds_broken: integer(dictionary.get(&format!("{prefix}beds_broken_bedwars"))),
        beds_lost: integer(dictionary.get(&format!("{prefix}beds_lost_bedwars"))),
        winstreak: optional_integer(dictionary.get(&format!("{prefix}winstreak"))),
    }
}

fn display_rank(player: &Value) -> String {
    if let Some(rank) = player.get("rank").and_then(Value::as_str) {
        if rank != "NORMAL" {
            return rank.replace('_', " ");
        }
    }
    if player.get("monthlyPackageRank").and_then(Value::as_str) == Some("SUPERSTAR") {
        return "MVP++".into();
    }
    match player
        .get("newPackageRank")
        .and_then(Value::as_str)
        .or_else(|| player.get("packageRank").and_then(Value::as_str))
        .unwrap_or("")
    {
        "MVP_PLUS" => "MVP+".into(),
        "MVP" => "MVP".into(),
        "VIP_PLUS" => "VIP+".into(),
        "VIP" => "VIP".into(),
        _ => "NONE".into(),
    }
}

fn integer(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn optional_integer(value: Option<&Value>) -> Option<i64> {
    value.map(|v| integer(Some(v)))
}

fn number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn parses_overall_and_mode_stats_with_missing_fields() {
        let json = r#"
        {
          "success": true,
          "player": {
            "uuid": "00112233445566778899aabbccddeeff",
            "displayname": "FixturePlayer",
            "newPackageRank": "MVP_PLUS",
            "networkExp": 100000,
            "achievements": {"bedwars_level": 123},
            "stats": {"Bedwars": {
              "wins_bedwars": 80,
              "losses_bedwars": 20,
              "final_kills_bedwars": 500,
              "final_deaths_bedwars": 100,
              "beds_broken_bedwars": 200,
              "beds_lost_bedwars": 80,
              "eight_two_wins_bedwars": 50,
              "eight_two_losses_bedwars": 10
            }}
          }
        }
        "#;
        let profile = HypixelPlayerParser::parse_with_fetched_at(
            json.as_bytes(),
            Utc.timestamp_opt(1, 0).unwrap(),
        )
        .unwrap();
        assert_eq!(profile.name, "FixturePlayer");
        assert_eq!(profile.rank, "MVP+");
        assert_eq!(profile.bed_wars_stars, 123);
        assert_eq!(profile.overall().fkdr(), 5.0);
        assert_eq!(profile.modes.get(&BedWarsMode::Doubles).unwrap().wins, 50);
        assert_eq!(profile.modes.get(&BedWarsMode::Solo).unwrap().wins, 0);
    }

    #[test]
    fn null_player_is_not_found() {
        let err = HypixelPlayerParser::parse(br#"{"success":true,"player":null}"#).unwrap_err();
        assert_eq!(err, HypixelApiError::PlayerNotFound);
    }

    #[test]
    fn monthly_rank_wins() {
        let json = br#"{"success":true,"player":{"uuid":"a","displayname":"Name","monthlyPackageRank":"SUPERSTAR","achievements":{},"stats":{}}}"#;
        assert_eq!(HypixelPlayerParser::parse(json).unwrap().rank, "MVP++");
    }
}
