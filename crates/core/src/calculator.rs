use crate::models::{BedWarsStats, RiskSignal};

pub struct BedWarsCalculator;

impl BedWarsCalculator {
    fn logarithmic_score(value: f64, cap: f64) -> f64 {
        if value <= 0.0 || cap <= 0.0 {
            return 0.0;
        }
        (value.ln_1p() / cap.ln_1p()).min(1.0)
    }

    pub fn power_score(stars: i64, stats: &BedWarsStats) -> f64 {
        let fkdr = Self::logarithmic_score(stats.fkdr(), 10.0);
        let wlr = Self::logarithmic_score(stats.wlr(), 5.0);
        let beds = Self::logarithmic_score(stats.beds_per_loss(), 10.0);
        let star_score = ((stars.max(0) as f64) / 500.0).min(1.0);
        (0.40 * fkdr + 0.25 * wlr + 0.20 * beds + 0.15 * star_score) * 100.0
    }

    pub fn network_level(from_experience: f64) -> f64 {
        if from_experience <= 0.0 {
            return 1.0;
        }
        ((12_250_000.0 + 2_000.0 * from_experience).sqrt() - 3_500.0) / 1_000.0
    }

    pub fn risk_signals(stars: i64, network_level: f64, stats: &BedWarsStats) -> Vec<RiskSignal> {
        if stats.games_played() < 100 {
            return vec![];
        }
        let mut signals = Vec::new();
        if stars < 100 && stats.fkdr() >= 10.0 {
            signals.push(RiskSignal {
                id: "high-fkdr-low-stars".into(),
                title: "Unusual stat pattern".into(),
                explanation: "FKDR is unusually high for a profile below 100 BedWars stars. This can have legitimate causes and is not proof of cheating.".into(),
            });
        }
        if network_level < 25.0 && stats.fkdr() >= 5.0 {
            signals.push(RiskSignal {
                id: "high-fkdr-low-network-level".into(),
                title: "Low-level high ratio".into(),
                explanation: "The profile has a high FKDR and a low Hypixel network level. This may be an experienced player's alternate account.".into(),
            });
        }
        signals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_use_one_as_zero_denominator_floor() {
        let stats = BedWarsStats {
            kills: 10,
            deaths: 0,
            final_kills: 8,
            final_deaths: 0,
            wins: 5,
            losses: 0,
            beds_broken: 7,
            beds_lost: 0,
            winstreak: None,
        };
        assert_eq!(stats.kdr(), 10.0);
        assert_eq!(stats.fkdr(), 8.0);
        assert_eq!(stats.wlr(), 5.0);
        assert_eq!(stats.beds_per_loss(), 7.0);
    }

    #[test]
    fn power_score_is_bounded_and_weighted() {
        let strong = BedWarsStats {
            final_kills: 3_000,
            final_deaths: 300,
            wins: 1_000,
            losses: 200,
            beds_broken: 2_000,
            beds_lost: 200,
            ..Default::default()
        };
        let weak = BedWarsStats {
            final_kills: 20,
            final_deaths: 100,
            wins: 10,
            losses: 100,
            beds_broken: 10,
            beds_lost: 100,
            ..Default::default()
        };
        let strong_score = BedWarsCalculator::power_score(500, &strong);
        let weak_score = BedWarsCalculator::power_score(20, &weak);
        assert!(strong_score > weak_score);
        assert!(strong_score <= 100.0);
        assert!(weak_score >= 0.0);
    }

    #[test]
    fn risk_signal_requires_sample_and_explains_uncertainty() {
        let stats = BedWarsStats {
            final_kills: 2_000,
            final_deaths: 100,
            wins: 90,
            losses: 10,
            ..Default::default()
        };
        assert!(!BedWarsCalculator::risk_signals(50, 15.0, &stats).is_empty());
        let tiny = BedWarsStats {
            final_kills: 200,
            final_deaths: 1,
            wins: 10,
            losses: 0,
            ..Default::default()
        };
        assert!(BedWarsCalculator::risk_signals(10, 5.0, &tiny).is_empty());
    }

    #[test]
    fn network_level_starts_at_one() {
        assert_eq!(BedWarsCalculator::network_level(0.0), 1.0);
        assert!(BedWarsCalculator::network_level(100_000.0) > 1.0);
    }
}
