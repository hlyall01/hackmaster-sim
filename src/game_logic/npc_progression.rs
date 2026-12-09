use super::{MASTERY_GROUPS, PlayerConfig, normalized_group_mastery};
use crate::character::{MasteryState, Progression, ProgressionTier};
use serde::{Deserialize, Serialize};
mod abilities;
mod talent_spending;
pub use abilities::{AbilityChoice, AbilityQuality, ability_archetypes};
pub use talent_spending::{NpcTalentRules, SpendingHistory};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcMode {
    pub archetype: String,
    pub weapon_skill: WeaponSkill,
    pub starting: AbilityChoice,
    pub separate_progression: Option<AbilityChoice>,
    pub looks_roll: u8,
    #[serde(default, skip_serializing_if = "SpendingHistory::is_empty")]
    pub spending: SpendingHistory,
}

impl Default for NpcMode {
    fn default() -> Self {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        Self {
            archetype: "Fighter".into(),
            weapon_skill: WeaponSkill::default(),
            starting: AbilityChoice::default(),
            separate_progression: None,
            looks_roll: (0..3).map(|_| rng.gen_range(1u8..=6)).sum(),
            spending: Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeaponSkill {
    None,
    Min,
    #[default]
    Low,
    Med,
    High,
}

impl WeaponSkill {
    pub const ALL: [Self; 5] = [Self::None, Self::Min, Self::Low, Self::Med, Self::High];

    fn rank(self, level: u8) -> i32 {
        let unlocks: &[u8] = match self {
            Self::None => &[],
            Self::Min => &[5, 9, 13, 17],
            Self::Low => &[4, 7, 10, 14, 19],
            Self::Med => &[3, 6, 9, 12, 16],
            Self::High => &[2, 4, 7, 10, 13, 16],
        };
        unlocks.partition_point(|&at| at <= level) as i32
    }
}

pub struct ApArchetype {
    pub name: String,
    levels: Vec<Progression>,
}

pub fn ap_archetypes() -> &'static [ApArchetype] {
    static TABLE: std::sync::OnceLock<Vec<ApArchetype>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        use ProgressionTier::*;
        let tiers = [I, II, III, IV, V, VI];
        let mut profiles = Vec::<ApArchetype>::new();
        for line in include_str!("../../data/sim/archetype_advancement_talents.txt")
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            let mut cells = line.split('\t');
            let first = cells.next().unwrap();
            let Ok(level) = first.parse::<usize>() else {
                let mut name = if first == "barb" { "barbarian" } else { first }.to_owned();
                name[..1].make_ascii_uppercase();
                profiles.push(ApArchetype {
                    name,
                    levels: Vec::new(),
                });
                continue;
            };
            let profile = profiles
                .last_mut()
                .expect("AP rows follow an archetype heading");
            assert_eq!(
                level,
                profile.levels.len() + 1,
                "AP levels must be consecutive"
            );
            // Empty cells retain the previous level's tier in that column.
            let mut row = profile.levels.last().copied().unwrap_or_default();
            let die = row.initiative_die.get_or_insert(I);
            for tier in [
                &mut row.health,
                &mut row.attack,
                &mut row.speed,
                &mut row.initiative,
                die,
            ] {
                let cell = cells.next().expect("AP rows have five tier columns");
                if !cell.is_empty() {
                    *tier = tiers[cell.parse::<usize>().expect("numeric AP tier") - 1];
                }
            }
            profile.levels.push(row);
        }
        assert!(
            profiles.iter().all(|p| p.levels.len() == 20),
            "AP archetypes cover levels 1–20"
        );
        profiles
    })
}

impl NpcMode {
    pub fn advancement(&self, level: u8) -> Option<Progression> {
        let profile = ap_archetypes().iter().find(|a| a.name == self.archetype)?;
        Some(profile.levels[usize::from(level.clamp(1, 20)) - 1])
    }
}

impl PlayerConfig {
    pub fn apply_npc_progression(&mut self, races: &[super::RaceSpec]) {
        let Some(mode) = &mut self.npc_mode else { return };
        mode.spending.trim_to_level(self.level, &mut self.talents);
        if let Some(progression) = mode.advancement(self.level) {
            self.progression = progression;
        }
        let weapon_skill = mode.weapon_skill;
        self.apply_weapon_skill(weapon_skill);
        self.apply_npc_abilities(races);
    }

    pub fn apply_weapon_skill(&mut self, skill: WeaponSkill) {
        let rank = skill.rank(self.level);
        let points = MasteryState {
            attack: rank,
            damage: rank,
            speed: rank,
            defense: rank,
        };
        for group in MASTERY_GROUPS {
            self.weapon_masteries
                .insert(group, normalized_group_mastery(group, points));
        }
    }
}
