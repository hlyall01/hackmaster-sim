use super::super::{PlayerConfig, RaceSpec, race_changes::replace_ability_adjustments};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbilityQuality {
    #[default]
    Common,
    Normal,
    Elite,
    Heroic,
}

impl AbilityQuality {
    pub const ALL: [Self; 4] = [Self::Common, Self::Normal, Self::Elite, Self::Heroic];

    pub fn next(self) -> Self {
        match self {
            Self::Common => Self::Normal,
            Self::Normal => Self::Elite,
            Self::Elite => Self::Heroic,
            Self::Heroic => Self::Common,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityChoice {
    pub archetype: String,
    pub quality: AbilityQuality,
}

impl Default for AbilityChoice {
    fn default() -> Self {
        Self {
            archetype: "Jack".into(),
            quality: AbilityQuality::default(),
        }
    }
}

#[derive(Deserialize)]
struct StatRow {
    #[serde(deserialize_with = "deserialize_start")]
    start: Option<u16>,
    gains: LevelGains,
}

fn deserialize_start<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u16>, D::Error> {
    use serde::de::Error;
    let value = String::deserialize(deserializer)?;
    if value == "3d6" {
        return Ok(None);
    }
    let invalid = || D::Error::custom(format!("invalid NPC starting score {value}"));
    let (base, fraction) = value.split_once('/').ok_or_else(invalid)?;
    let base: u8 = base.parse().map_err(|_| invalid())?;
    let fraction: u8 = fraction.parse().map_err(|_| invalid())?;
    if !(1..=25).contains(&base) || !(1..=100).contains(&fraction) {
        return Err(invalid());
    }
    Ok(Some(u16::from(base) * 100 + u16::from(fraction) - 1))
}

#[derive(Deserialize)]
struct LevelGains {
    #[serde(rename = "2-5")]
    levels_2_5: u8,
    #[serde(rename = "6-10")]
    levels_6_10: u8,
    #[serde(rename = "11-15")]
    levels_11_15: u8,
    #[serde(rename = "16-20")]
    levels_16_20: u8,
}

impl LevelGains {
    fn by_band(&self) -> [u8; 4] {
        [
            self.levels_2_5,
            self.levels_6_10,
            self.levels_11_15,
            self.levels_16_20,
        ]
    }
}

#[derive(Deserialize)]
struct StatRows {
    str: StatRow,
    dex: StatRow,
    int: StatRow,
    wis: StatRow,
    con: StatRow,
    lks: StatRow,
    cha: StatRow,
}

#[derive(Deserialize)]
struct AbilityTable {
    name: String,
    common: StatRows,
    normal: StatRows,
    elite: StatRows,
    heroic: StatRows,
}

impl AbilityTable {
    fn rows(&self, quality: AbilityQuality) -> [&StatRow; 7] {
        let stats = match quality {
            AbilityQuality::Common => &self.common,
            AbilityQuality::Normal => &self.normal,
            AbilityQuality::Elite => &self.elite,
            AbilityQuality::Heroic => &self.heroic,
        };
        [
            &stats.str, &stats.dex, &stats.int, &stats.wis, &stats.con, &stats.lks, &stats.cha,
        ]
    }
}

static TABLES: LazyLock<Vec<AbilityTable>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../data/sim/npc_ability_progressions.json"
    ))
    .expect("invalid NPC ability progression catalog")
});

pub fn ability_archetypes() -> impl Iterator<Item = String> {
    TABLES.iter().map(|t| t.name.clone())
}

impl PlayerConfig {
    pub fn apply_npc_abilities(&mut self, races: &[RaceSpec]) {
        let Some(mode) = &self.npc_mode else { return };
        let start = &mode.starting;
        let growth = mode.separate_progression.as_ref().unwrap_or(start);
        let Some(base) = TABLES.iter().find(|t| t.name == start.archetype) else {
            return;
        };
        let Some(gains) = TABLES.iter().find(|t| t.name == growth.archetype) else {
            return;
        };
        let level = self.level.clamp(1, 20);
        // Count attained levels in 2–5, 6–10, 11–15 and 16–20 independently.
        let attained = [(1, 4), (5, 5), (10, 5), (15, 5)]
            .map(|(before, width)| u16::from(level.saturating_sub(before).min(width)));
        let scores = [
            (&mut self.strength_base, &mut self.strength_pct),
            (&mut self.dex_base, &mut self.dex_pct),
            (&mut self.intelligence, &mut self.intelligence_pct),
            (&mut self.wisdom, &mut self.wisdom_pct),
            (&mut self.constitution, &mut self.constitution_pct),
            (&mut self.looks, &mut self.looks_pct),
            (&mut self.charisma, &mut self.charisma_pct),
        ];
        for (((whole, percentile), starting_row), growth_row) in scores
            .into_iter()
            .zip(base.rows(start.quality))
            .zip(gains.rows(growth.quality))
        {
            let initial = starting_row
                .start
                .unwrap_or(u16::from(mode.looks_roll) * 100);
            let increase: u16 = growth_row
                .gains
                .by_band()
                .into_iter()
                .zip(attained)
                .map(|(per_level, count)| u16::from(per_level) * count)
                .sum();
            let total = initial + increase;
            *whole = (total / 100) as u8;
            *percentile = (total % 100 + 1) as u8;
        }
        self.race_score_overflow = None;
        if let Some(race) = races
            .iter()
            .find(|r| Some(r.id.as_str()) == self.race_id.as_deref())
        {
            replace_ability_adjustments(self, Default::default(), race.ability_adjustments);
            self.race_applied = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_logic::{WeaponId, npc_progression::NpcMode};

    #[test]
    fn catalog_names_uniquely_identify_saved_choices() {
        let mut names = std::collections::HashSet::new();
        for name in ability_archetypes() {
            assert!(!name.trim().is_empty());
            assert!(
                names.insert(name.clone()),
                "duplicate ability archetype: {name}"
            );
        }
        assert!(names.contains(&AbilityChoice::default().archetype));
    }

    #[test]
    fn warrior_and_brute_apply_each_quality_through_level_twenty() {
        use AbilityQuality::{Common, Elite, Heroic, Normal};
        let mut player = PlayerConfig::new("NPC", WeaponId::new(0));
        player.level = 20;
        for (name, quality, expected) in [
            (
                "Warrior",
                Common,
                [(16, 92), (11, 51), (10, 36), (16, 88), (16, 88), (9, 17)],
            ),
            (
                "Warrior",
                Normal,
                [(18, 50), (12, 45), (11, 21), (18, 50), (18, 41), (10, 6)],
            ),
            (
                "Warrior",
                Elite,
                [(20, 13), (13, 34), (12, 5), (20, 13), (20, 3), (10, 86)],
            ),
            (
                "Warrior",
                Heroic,
                [(21, 32), (14, 4), (12, 84), (21, 32), (21, 36), (11, 60)],
            ),
            (
                "Brute",
                Common,
                [(19, 89), (8, 17), (11, 65), (11, 61), (19, 89), (10, 51)],
            ),
            (
                "Brute",
                Normal,
                [(21, 81), (9, 1), (12, 55), (12, 55), (21, 81), (11, 40)],
            ),
            (
                "Brute",
                Elite,
                [(23, 64), (9, 81), (13, 58), (13, 58), (23, 64), (12, 29)],
            ),
            (
                "Brute",
                Heroic,
                [(25, 7), (10, 55), (14, 38), (14, 37), (25, 7), (13, 4)],
            ),
        ] {
            player.npc_mode = Some(NpcMode {
                starting: AbilityChoice {
                    archetype: name.into(),
                    quality,
                },
                looks_roll: 14,
                ..NpcMode::default()
            });
            player.apply_npc_progression(&[]);
            assert_eq!(
                [
                    (player.strength_base, player.strength_pct),
                    (player.intelligence, player.intelligence_pct),
                    (player.wisdom, player.wisdom_pct),
                    (player.dex_base, player.dex_pct),
                    (player.constitution, player.constitution_pct),
                    (player.charisma, player.charisma_pct),
                ],
                expected,
                "{name} {quality:?}"
            );
            assert_eq!((player.looks, player.looks_pct), (14, 1));
        }
    }

    #[test]
    fn brute_starting_scores_can_use_warrior_level_gains() {
        let mut player = PlayerConfig::new("NPC", WeaponId::new(0));
        player.npc_mode = Some(NpcMode {
            starting: AbilityChoice {
                archetype: "Brute".into(),
                quality: AbilityQuality::Elite,
            },
            separate_progression: Some(AbilityChoice {
                archetype: "Warrior".into(),
                quality: AbilityQuality::Common,
            }),
            ..NpcMode::default()
        });
        for (level, strength) in [(1, (16, 1)), (5, (16, 57)), (6, (16, 75)), (20, (19, 92))] {
            player.level = level;
            player.apply_npc_progression(&[]);
            assert_eq!((player.strength_base, player.strength_pct), strength);
        }
    }

    #[test]
    fn jack_uses_attained_levels_and_keeps_looks_when_recalculating() {
        let mut player = PlayerConfig::new("Jack", WeaponId::new(0));
        player.npc_mode = Some(NpcMode {
            looks_roll: 14,
            ..NpcMode::default()
        });
        for (level, score) in [
            (1, (11, 1)),
            (5, (11, 37)),
            (6, (11, 49)),
            (10, (11, 97)),
            (11, (12, 12)),
            (15, (12, 72)),
            (16, (12, 90)),
            (20, (13, 62)),
            (2, (11, 10)),
        ] {
            player.level = level;
            player.apply_npc_progression(&[]);
            assert_eq!((player.strength_base, player.strength_pct), score);
            assert_eq!((player.looks, player.looks_pct), (14, 1));
        }
        player.level = 20;
        player.npc_mode.as_mut().unwrap().starting.quality = AbilityQuality::Normal;
        player.apply_npc_progression(&[]);
        assert_eq!((player.dex_base, player.dex_pct), (14, 85));
        assert_eq!((player.charisma, player.charisma_pct), (14, 86));
        let mode = player.npc_mode.as_mut().unwrap();
        mode.separate_progression = Some(AbilityChoice {
            quality: AbilityQuality::Elite,
            ..mode.starting.clone()
        });
        player.apply_npc_progression(&[]);
        assert_eq!((player.dex_base, player.dex_pct), (15, 59));
        assert_eq!((player.charisma, player.charisma_pct), (15, 59));
        player.level = 1;
        player.apply_npc_progression(&[]);
        assert_eq!((player.dex_base, player.dex_pct), (11, 51));
        assert_eq!(player.looks, 14);
    }
}
