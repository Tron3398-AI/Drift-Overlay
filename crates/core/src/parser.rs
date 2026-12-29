use crate::models::RosterIdentity;
use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    Context {
        phase: String,
        mode: Option<String>,
        map: Option<String>,
    },
    Roster(Vec<RosterIdentity>),
    Party(Vec<String>),
    SessionDelta {
        wins: i64,
        losses: i64,
        finals: i64,
        beds: i64,
    },
}

#[derive(Debug, Default)]
pub struct LunarLogParser {
    roster_names: Vec<String>,
    party_names: Vec<String>,
}

impl LunarLogParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.roster_names.clear();
        self.party_names.clear();
    }

    pub fn consume(&mut self, raw_line: &str) -> Vec<LogEvent> {
        let Some(chat) = chat_message(raw_line) else {
            return vec![];
        };
        let line = strip_formatting(chat).trim().to_string();
        if line.is_empty() {
            return vec![];
        }
        let mut events = Vec::new();

        if line.starts_with("Sending you to ") {
            self.roster_names.clear();
            events.push(LogEvent::Roster(vec![]));
            events.push(LogEvent::Context {
                phase: "Joining BedWars…".into(),
                mode: None,
                map: None,
            });
            return events;
        }

        if let Some((true, mode, map)) = parse_game_context(&line) {
            events.push(LogEvent::Context {
                phase: "Pregame".into(),
                mode,
                map,
            });
        }

        if let Some(joined_name) = capture_joined_name(&line) {
            append_unique(&mut self.roster_names, joined_name);
            events.push(LogEvent::Roster(self.roster_identities()));
        }

        let lower = line.to_lowercase();
        if lower == "bed wars" {
            events.push(LogEvent::Context {
                phase: "In Game".into(),
                mode: None,
                map: None,
            });
        } else if lower.starts_with("the game starts in ") {
            events.push(LogEvent::Context {
                phase: "Pregame".into(),
                mode: None,
                map: None,
            });
        }

        if line == "VICTORY!" {
            events.push(LogEvent::SessionDelta {
                wins: 1,
                losses: 0,
                finals: 0,
                beds: 0,
            });
        } else if line == "DEFEAT!" {
            events.push(LogEvent::SessionDelta {
                wins: 0,
                losses: 1,
                finals: 0,
                beds: 0,
            });
        }
        if let Some(value) = summary_value(&line, "Final Kills:") {
            events.push(LogEvent::SessionDelta {
                wins: 0,
                losses: 0,
                finals: value,
                beds: 0,
            });
        }
        if let Some(value) = summary_value(&line, "Beds Broken:") {
            events.push(LogEvent::SessionDelta {
                wins: 0,
                losses: 0,
                finals: 0,
                beds: value,
            });
        }

        if line.to_uppercase().starts_with("ONLINE:") {
            let content = line.split_once(':').map(|(_, rhs)| rhs).unwrap_or("");
            let names = extract_names(content);
            if !names.is_empty() {
                self.roster_names = names;
                events.push(LogEvent::Roster(self.roster_identities()));
            }
        }

        if (lower.starts_with("party members (") || lower == "party members") && !line.contains(':')
        {
            self.party_names.clear();
            events.push(LogEvent::Party(vec![]));
        } else if lower.starts_with("party leader:")
            || lower.starts_with("party moderators:")
            || lower.starts_with("party members:")
        {
            if let Some((_, tail)) = line.split_once(':') {
                for name in extract_names(tail) {
                    append_unique(&mut self.party_names, name);
                }
                events.push(LogEvent::Party(self.party_names.clone()));
                events.push(LogEvent::Roster(self.roster_identities()));
            }
        } else if lower.contains("party was disbanded")
            || lower == "you left the party."
            || lower.contains("not currently in a party")
        {
            self.party_names.clear();
            events.push(LogEvent::Party(vec![]));
            events.push(LogEvent::Roster(self.roster_identities()));
        } else if let Some(name) = party_change_name(&line, " joined the party.") {
            append_unique(&mut self.party_names, name);
            events.push(LogEvent::Party(self.party_names.clone()));
            events.push(LogEvent::Roster(self.roster_identities()));
        } else if let Some(name) = party_change_name(&line, " has left the party.")
            .or_else(|| party_change_name(&line, " left the party."))
            .or_else(|| party_change_name(&line, " has been removed from the party."))
        {
            self.party_names.retain(|p| !p.eq_ignore_ascii_case(&name));
            events.push(LogEvent::Party(self.party_names.clone()));
            events.push(LogEvent::Roster(self.roster_identities()));
        }

        events
    }

    fn roster_identities(&self) -> Vec<RosterIdentity> {
        self.roster_names
            .iter()
            .map(|name| {
                RosterIdentity::new(
                    name.clone(),
                    self.party_names
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(name)),
                )
            })
            .collect()
    }
}

fn chat_message(line: &str) -> Option<&str> {
    line.find("[CHAT] ")
        .map(|idx| &line[idx + "[CHAT] ".len()..])
}

fn strip_formatting(text: &str) -> String {
    Regex::new(r"§[0-9A-FK-ORa-fk-or]")
        .unwrap()
        .replace_all(text, "")
        .into_owned()
}

fn parse_game_context(line: &str) -> Option<(bool, Option<String>, Option<String>)> {
    if !(line.starts_with('{') && line.ends_with('}')) {
        return None;
    }
    let object: Value = serde_json::from_str(line).ok()?;
    let game_type = object.get("gametype")?.as_str()?;
    let mode = object
        .get("mode")
        .and_then(Value::as_str)
        .map(friendly_mode);
    let map = object
        .get("map")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some((game_type.eq_ignore_ascii_case("BEDWARS"), mode, map))
}

fn friendly_mode(value: &str) -> String {
    match value.to_uppercase().as_str() {
        "BEDWARS_EIGHT_ONE" => "Solo".into(),
        "BEDWARS_EIGHT_TWO" => "Doubles".into(),
        "BEDWARS_FOUR_THREE" => "3v3v3v3".into(),
        "BEDWARS_FOUR_FOUR" => "4v4v4v4".into(),
        "BEDWARS_TWO_FOUR" => "4v4".into(),
        _ => title_case(&value.replace("BEDWARS_", "").replace('_', " ")),
    }
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn capture_joined_name(line: &str) -> Option<String> {
    let re = Regex::new(r"^(?:\[[^]]+\]\s*)?([A-Za-z0-9_]{1,16}) has joined \([0-9]+/[0-9]+\)!$")
        .unwrap();
    re.captures(line)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
}

fn extract_names(text: &str) -> Vec<String> {
    let without_ranks = Regex::new(r"\[[^]]+\]")
        .unwrap()
        .replace_all(text, " ")
        .replace('●', " ");
    let re = Regex::new(r"[A-Za-z0-9_]{1,16}").unwrap();
    let ignored = ["online", "offline", "none"];
    re.find_iter(&without_ranks)
        .filter(|m| {
            let before = without_ranks[..m.start()].chars().next_back();
            let after = without_ranks[m.end()..].chars().next();
            !is_name_char(before) && !is_name_char(after)
        })
        .map(|m| m.as_str().to_string())
        .filter(|value| !ignored.iter().any(|i| value.eq_ignore_ascii_case(i)))
        .collect()
}

fn is_name_char(ch: Option<char>) -> bool {
    ch.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn party_change_name(line: &str, marker: &str) -> Option<String> {
    let lower = line.to_lowercase();
    let idx = lower.find(marker)?;
    extract_names(&line[..idx]).into_iter().last()
}

fn summary_value(line: &str, label: &str) -> Option<i64> {
    line.strip_prefix(label)?.trim().parse().ok()
}

fn append_unique(list: &mut Vec<String>, name: String) {
    if !list
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(&name))
    {
        list.push(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "[18:00:00] [Client thread/INFO]: [CHAT] ";

    #[test]
    fn detects_bed_wars_context_and_automatic_queue_roster() {
        let mut parser = LunarLogParser::new();
        let context = parser.consume(&(PREFIX.to_owned() + r#"{"server":"mini5DM","gametype":"BEDWARS","mode":"BEDWARS_EIGHT_TWO","map":"Mirage"}"#));
        assert_eq!(
            context,
            vec![LogEvent::Context {
                phase: "Pregame".into(),
                mode: Some("Doubles".into()),
                map: Some("Mirage".into())
            }]
        );
        let first = parser.consume(&(PREFIX.to_owned() + "Alpha_Player has joined (1/2)!"));
        assert_eq!(
            first,
            vec![LogEvent::Roster(vec![RosterIdentity::new(
                "Alpha_Player",
                false
            )])]
        );
        let second = parser.consume(&(PREFIX.to_owned() + "Beta has joined (2/2)!"));
        match &second[0] {
            LogEvent::Roster(roster) => assert_eq!(
                roster.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
                vec!["Alpha_Player", "Beta"]
            ),
            _ => panic!("expected roster"),
        }
    }

    #[test]
    fn who_response_replaces_roster_and_strips_ranks() {
        let mut parser = LunarLogParser::new();
        let events = parser
            .consume(&(PREFIX.to_owned() + "ONLINE: [MVP++] First_Name, [VIP] Second, Third"));
        match &events[0] {
            LogEvent::Roster(roster) => assert_eq!(
                roster.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
                vec!["First_Name", "Second", "Third"]
            ),
            _ => panic!("expected roster"),
        }
    }

    #[test]
    fn party_list_and_updates_mark_roster_members() {
        let mut parser = LunarLogParser::new();
        let _ = parser.consume(&(PREFIX.to_owned() + "First has joined (1/2)!"));
        let _ = parser.consume(&(PREFIX.to_owned() + "Second has joined (2/2)!"));
        let _ = parser.consume(&(PREFIX.to_owned() + "Party Members (2)"));
        let events = parser.consume(&(PREFIX.to_owned() + "Party Leader: §b[MVP§c+§b] First ●"));
        assert!(events.contains(&LogEvent::Party(vec!["First".into()])));
        match events.last().unwrap() {
            LogEvent::Roster(roster) => {
                assert!(roster.iter().find(|r| r.name == "First").unwrap().is_party)
            }
            _ => panic!("expected updated roster"),
        }
        let left = parser.consume(&(PREFIX.to_owned() + "[MVP+] First has left the party."));
        assert!(left.contains(&LogEvent::Party(vec![])));
    }

    #[test]
    fn server_transfer_clears_old_roster() {
        let mut parser = LunarLogParser::new();
        let _ = parser.consume(&(PREFIX.to_owned() + "OldPlayer has joined (1/1)!"));
        let events = parser.consume(&(PREFIX.to_owned() + "Sending you to mini12AB!"));
        assert!(events.contains(&LogEvent::Roster(vec![])));
        assert!(events.contains(&LogEvent::Context {
            phase: "Joining BedWars…".into(),
            mode: None,
            map: None
        }));
    }

    #[test]
    fn ordinary_chat_is_ignored() {
        let mut parser = LunarLogParser::new();
        assert!(parser
            .consume(&(PREFIX.to_owned() + "[MVP+] Player: hello everyone"))
            .is_empty());
        assert!(parser
            .consume("[18:00:00] [Render thread/INFO]: unrelated log line")
            .is_empty());
    }

    #[test]
    fn vanilla_render_thread_chat_is_supported() {
        let mut parser = LunarLogParser::new();
        let events = parser.consume("[18:00:00] [Render thread/INFO]: [CHAT] ONLINE: One, Two");
        assert_eq!(
            events,
            vec![LogEvent::Roster(vec![
                RosterIdentity::new("One", false),
                RosterIdentity::new("Two", false)
            ])]
        );
    }

    #[test]
    fn session_results_are_parsed_from_end_of_game_summary() {
        let mut parser = LunarLogParser::new();
        assert_eq!(
            parser.consume(&(PREFIX.to_owned() + "VICTORY!")),
            vec![LogEvent::SessionDelta {
                wins: 1,
                losses: 0,
                finals: 0,
                beds: 0
            }]
        );
        assert_eq!(
            parser.consume(&(PREFIX.to_owned() + "Final Kills: 4")),
            vec![LogEvent::SessionDelta {
                wins: 0,
                losses: 0,
                finals: 4,
                beds: 0
            }]
        );
        assert_eq!(
            parser.consume(&(PREFIX.to_owned() + "Beds Broken: 2")),
            vec![LogEvent::SessionDelta {
                wins: 0,
                losses: 0,
                finals: 0,
                beds: 2
            }]
        );
        assert_eq!(
            parser.consume(&(PREFIX.to_owned() + "DEFEAT!")),
            vec![LogEvent::SessionDelta {
                wins: 0,
                losses: 1,
                finals: 0,
                beds: 0
            }]
        );
    }
}
