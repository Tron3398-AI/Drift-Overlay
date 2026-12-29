use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BedWarsMode {
    Overall,
    Solo,
    Doubles,
    Threes,
    Fours,
    FourVFour,
}

impl BedWarsMode {
    pub fn title(self) -> &'static str {
        match self {
            BedWarsMode::Overall => "Overall",
            BedWarsMode::Solo => "Solo",
            BedWarsMode::Doubles => "Doubles",
            BedWarsMode::Threes => "3v3v3v3",
            BedWarsMode::Fours => "4v4v4v4",
            BedWarsMode::FourVFour => "4v4",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BedWarsStats {
    pub kills: i64,
    pub deaths: i64,
    pub final_kills: i64,
    pub final_deaths: i64,
    pub wins: i64,
    pub losses: i64,
    pub beds_broken: i64,
    pub beds_lost: i64,
    pub winstreak: Option<i64>,
}

impl BedWarsStats {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn games_played(&self) -> i64 {
        self.wins + self.losses
    }
    pub fn fkdr(&self) -> f64 {
        self.final_kills as f64 / self.final_deaths.max(1) as f64
    }
    pub fn kdr(&self) -> f64 {
        self.kills as f64 / self.deaths.max(1) as f64
    }
    pub fn wlr(&self) -> f64 {
        self.wins as f64 / self.losses.max(1) as f64
    }
    pub fn beds_per_loss(&self) -> f64 {
        self.beds_broken as f64 / self.beds_lost.max(1) as f64
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskSignal {
    pub id: String,
    pub title: String,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerProfile {
    pub uuid: String,
    pub name: String,
    pub rank: String,
    pub bed_wars_stars: i64,
    pub network_level: f64,
    pub modes: HashMap<BedWarsMode, BedWarsStats>,
    pub fetched_at: DateTime<Utc>,
}

impl PlayerProfile {
    pub fn overall(&self) -> BedWarsStats {
        self.modes
            .get(&BedWarsMode::Overall)
            .cloned()
            .unwrap_or_default()
    }
    pub fn power_score(&self) -> f64 {
        crate::calculator::BedWarsCalculator::power_score(self.bed_wars_stars, &self.overall())
    }
    pub fn is_low_sample(&self) -> bool {
        self.overall().games_played() < 100
    }
    pub fn risk_signals(&self) -> Vec<RiskSignal> {
        crate::calculator::BedWarsCalculator::risk_signals(
            self.bed_wars_stars,
            self.network_level,
            &self.overall(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RosterIdentity {
    pub uuid: Option<String>,
    pub name: String,
    pub team: Option<String>,
    pub is_party: bool,
}

impl RosterIdentity {
    pub fn new(name: impl Into<String>, is_party: bool) -> Self {
        Self {
            uuid: None,
            name: name.into(),
            team: None,
            is_party,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerStatsSummary {
    pub stars: i64,
    pub fkdr: f64,
    pub wlr: f64,
    pub kdr: f64,
    pub beds_per_loss: f64,
    pub wins: i64,
    pub finals: i64,
    pub beds: i64,
    pub games: i64,
    pub winstreak: Option<i64>,
    pub rank: String,
    pub hypixel_level: f64,
}

impl PlayerStatsSummary {
    pub fn from_profile(profile: &PlayerProfile) -> Self {
        let overall = profile.overall();
        Self {
            stars: profile.bed_wars_stars,
            fkdr: overall.fkdr(),
            wlr: overall.wlr(),
            kdr: overall.kdr(),
            beds_per_loss: overall.beds_per_loss(),
            wins: overall.wins,
            finals: overall.final_kills,
            beds: overall.beds_broken,
            games: overall.games_played(),
            winstreak: overall.winstreak,
            rank: profile.rank.clone(),
            hypixel_level: profile.network_level,
        }
    }
}
