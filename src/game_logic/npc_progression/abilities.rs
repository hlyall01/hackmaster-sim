use super::super::{PlayerConfig, RaceSpec, race_changes::replace_ability_adjustments};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbilityQuality {
    #[default]
    Normal,
    Elite,
    Heroic,
}

impl AbilityQuality {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Elite, Self::Heroic];

    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Elite,
            Self::Elite => Self::Heroic,
            Self::Heroic => Self::Normal,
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
            quality: AbilityQuality::Normal,
        }
    }
}

struct StatRow {
    // Hundredths from /01. None uses the NPC's saved 3d6 roll.
    start: [Option<u16>; 3],
    gains: [[u16; 4]; 3],
}

struct AbilityTable {
    name: String,
    rows: [StatRow; 7],
}

static TABLES: LazyLock<Vec<AbilityTable>> = LazyLock::new(|| {
    [include_str!(
        "../../../data/sim/ability_score_archetype_example.txt"
    )]
    .iter()
    .map(|source| {
        let mut lines = source.lines();
        let mut name = lines
            .next()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned();
        name[..1].make_ascii_uppercase();
        let rows = ["str", "dex", "int", "wis", "con", "lks", "cha"].map(|stat| {
            let mut cells = lines
                .clone()
                .map(str::split_whitespace)
                .find(|row| row.clone().next() == Some(stat))
                .expect("missing NPC ability row");
            cells.next();
            let start = std::array::from_fn(|_| {
                let value = cells.next().expect("missing starting score");
                if value == "3d6" {
                    return None;
                }
                let (base, fraction) = value.split_once('/').expect("expected base/percentile");
                Some(base.parse::<u16>().unwrap() * 100 + fraction.parse::<u16>().unwrap() - 1)
            });
            let gains = if cells.clone().next().is_none() {
                [[0; 4]; 3]
            } else {
                std::array::from_fn(|_| {
                    std::array::from_fn(|_| {
                        cells.next().expect("missing level band").parse().unwrap()
                    })
                })
            };
            StatRow { start, gains }
        });
        AbilityTable { name, rows }
    })
    .collect()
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
        for (i, (whole, percentile)) in scores.into_iter().enumerate() {
            let initial = base.rows[i].start[start.quality as usize]
                .unwrap_or(u16::from(mode.looks_roll) * 100);
            let increase: u16 = gains.rows[i].gains[growth.quality as usize]
                .into_iter()
                .zip(attained)
                .map(|(per_level, count)| per_level * count)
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
        player.npc_mode.as_mut().unwrap().starting.quality = AbilityQuality::Elite;
        player.apply_npc_progression(&[]);
        assert_eq!((player.dex_base, player.dex_pct), (14, 85));
        assert_eq!((player.charisma, player.charisma_pct), (14, 86));
        let mode = player.npc_mode.as_mut().unwrap();
        mode.separate_progression = Some(AbilityChoice {
            quality: AbilityQuality::Heroic,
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
