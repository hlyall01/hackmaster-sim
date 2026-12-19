use super::modifiers::{
    ActiveEffects, CHRONOBLUR_EFFECT_ID, ModifierStack,
    STREAMLINE_EFFECT_ID, StatIdF32, StatIdI32, TemporaryEffect,
};
use crate::core::rules::DamageExprCache;
use crate::core::tactics::TacticalPolicy;
use std::sync::Arc;

const DEFAULT_GRID_HEIGHT: i32 = 11;
const DEFAULT_GRID_PADDING: i32 = 5;
const DEFAULT_TILE_SIZE_FT: f32 = 1.0;

#[derive(Clone, Copy, Debug)]
pub struct SimConfig {
    pub start_distance: f32,
    pub stop_distance: f32,
    /// Width of the initial formation, in tiles. Fighters can move beyond it.
    pub grid_width: i32,
    /// Height of the initial formation, in tiles.
    pub grid_height: i32,
    pub tile_size_ft: f32,
}

impl SimConfig {
    pub fn new(start_distance: f32, stop_distance: f32) -> Self {
        let start_tiles = (start_distance / DEFAULT_TILE_SIZE_FT).ceil() as i32;
        let grid_width = (start_tiles + DEFAULT_GRID_PADDING * 2 + 1).max(10);
        Self {
            start_distance,
            stop_distance,
            grid_width,
            grid_height: DEFAULT_GRID_HEIGHT,
            tile_size_ft: DEFAULT_TILE_SIZE_FT,
        }
    }

    pub fn set_start_distance(&mut self, start_distance: f32) {
        self.start_distance = start_distance;
        let start_tiles = (start_distance / self.tile_size_ft.max(0.01)).ceil() as i32;
        self.grid_width = (start_tiles + DEFAULT_GRID_PADDING * 2 + 1).max(10);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridPos {
    pub x: i32,
    pub y: i32,
}

impl GridPos {
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn manhattan_distance(self, other: GridPos) -> i32 {
        self.x.abs_diff(other.x).saturating_add(self.y.abs_diff(other.y)).min(i32::MAX as u32) as i32
    }

    /// One cardinal step toward the target, preferring x when the axes tie.
    pub(super) fn direction_to(self, other: Self) -> (i32, i32) {
        let dx = i64::from(other.x) - i64::from(self.x);
        let dy = i64::from(other.y) - i64::from(self.y);
        if dx.abs() >= dy.abs() {
            (dx.signum() as i32, 0)
        } else {
            (0, dy.signum() as i32)
        }
    }

    pub(super) fn offset(self, (dx, dy): (i32, i32), steps: i32) -> Self {
        Self::new(self.x.saturating_add(dx * steps), self.y.saturating_add(dy * steps))
    }

    pub fn clamp(self, width: i32, height: i32) -> Self {
        Self {
            x: self.x.clamp(0, width.saturating_sub(1)),
            y: self.y.clamp(0, height.saturating_sub(1)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SimActor {
    pub position: GridPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum WeaponSlot {
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageDie {
    pub sides: i32,
    pub penetrating: bool,
    pub penetration_triggers: Option<&'static [i32]>,
    pub penetrate_on_max_minus_one: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WeaponCache {
    pub max_range: Option<Option<f32>>,
    pub damage_dice: Option<Vec<DamageDie>>,
    pub jab_damage_dice: Option<Vec<DamageDie>>,
}

#[derive(Clone, Debug, Default)]
pub struct CombatantCache {
    pub primary: WeaponCache,
    pub secondary: WeaponCache,
}

#[derive(Clone, Debug)]
pub struct BuiltWeaponRange {
    name: Box<str>,
    bands: Option<[f32; 4]>,
    max: Option<f32>,
}

impl BuiltWeaponRange {
    pub fn new(name: &str, bands: Option<[f32; 4]>) -> Self {
        Self { name: name.into(), bands, max: bands.map(super::movement::max_range_for_bands) }
    }
}

impl WeaponProfile {
    pub(super) fn built_max_range(&self) -> Option<Option<f32>> {
        let cached = self.built_range.as_ref()?;
        (cached.bands == self.range_bands_feet && (cached.bands.is_some() || &*cached.name == self.name))
            .then_some(cached.max)
    }

    pub fn defender_knockback_step_adjustment(&self) -> i32 {
        if self.impaler_direction.is_some() { -5 } else { 0 }
    }
}

#[derive(Clone, Debug)]
pub struct WeaponProfile {
    pub attack_penetrates_early: bool,
    pub choose_fumble: bool,
    pub is_iron: bool,
    pub ranged_styles: super::RangedStyleProfile,
    pub name: String,
    pub damage_expr: String,
    pub damage_expr_cache: DamageExprCache,
    pub shield_damage_expr: Option<String>,
    pub shield_damage_expr_cache: Option<DamageExprCache>,
    pub armor_penetration: i32,
    pub speed: f32,
    pub reach_ft: f32,
    pub range_bands_feet: Option<[f32; 4]>,
    pub built_range: Option<BuiltWeaponRange>,
    pub range_distance_multiplier: f32,
    pub two_hand_grip: bool,
    pub use_jab: bool,
    pub jab_special_expr: Option<String>,
    pub jab_special_expr_cache: Option<DamageExprCache>,
    pub has_weapon: bool,
    pub defense_bonus_always: bool,
    pub uses_projectiles: bool,
    pub material_damage_bonus: i32,
    pub is_small_weapon: bool,
    pub is_unarmed: bool,
    pub hacking_or_piercing: bool,
    pub force_nonpenetrating_damage: bool,
    pub halve_damage: bool,
    pub ignore_all_dr: bool,
    pub internal_hemorrhage_damage: i32,
    pub use_close_hit_damage_expr: Option<String>,
    pub use_close_hit_damage_expr_cache: Option<DamageExprCache>,
    pub use_close_hit_jab_damage_expr_cache: Option<DamageExprCache>,
    pub use_close_hit_margin_less_than: i32,
    pub rose_of_arach: bool,
    pub crit_min_roll: i32,
    pub crit_min_roll_ranged: Option<i32>,
    pub crit_severity_bonus: i32,
    pub impaler_direction: Option<super::ImpalerDirection>,
}

impl WeaponProfile {
    /// Shared replacement-pool selection for simulation and macro generation.
    pub fn close_hit_damage_cache_for_attack(&self) -> Option<&DamageExprCache> {
        if self.use_close_hit_margin_less_than <= 0 { return None; }
        if self.use_jab {
            self.use_close_hit_jab_damage_expr_cache.as_ref()
                .or(self.use_close_hit_damage_expr_cache.as_ref())
        } else {
            self.use_close_hit_damage_expr_cache.as_ref()
        }
    }
    pub fn damage_expr_for_attack(&self) -> &str {
        if self.use_jab {
            self.jab_special_expr
                .as_deref()
                .unwrap_or(self.damage_expr.as_str())
        } else {
            self.damage_expr.as_str()
        }
    }

    pub fn damage_expr_cache_for_attack(&self) -> &DamageExprCache {
        if self.use_jab {
            self.jab_special_expr_cache
                .as_ref()
                .unwrap_or(&self.damage_expr_cache)
        } else {
            &self.damage_expr_cache
        }
    }

    pub fn halves_damage_for_attack(&self) -> bool {
        self.use_jab && self.jab_special_expr_cache.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalledShotDelayProfile {
    Standard,
    PrecisionCombatant,
    PrecisionAiming,
}

impl Default for CalledShotDelayProfile {
    fn default() -> Self {
        Self::Standard
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalledShotMatchup {
    Unopposed(CalledShotDelayProfile),
    DeceptiveDefender,
    Countered,
}

impl CalledShotDelayProfile {
    pub fn against(self, deceptive_defender: bool) -> CalledShotMatchup {
        match (self, deceptive_defender) {
            (_, false) => CalledShotMatchup::Unopposed(self),
            (Self::Standard, true) => CalledShotMatchup::DeceptiveDefender,
            (_, true) => CalledShotMatchup::Countered,
        }
    }
}

pub struct CalledShotDelay {
    pub expression: &'static str,
    pub(crate) dice: DamageExprCache,
}

pub const CALLED_SHOT_DECEPTIVE_DEFENDER_DELAY_EXPR: &str = "4d4p";

impl CalledShotDelay {
    fn new(expression: &'static str) -> Self {
        Self { expression, dice: DamageExprCache::new(expression) }
    }
}

impl CalledShotMatchup {
    pub fn delay(self, is_ranged: bool) -> &'static CalledShotDelay {
        use std::sync::LazyLock;
        static D2: LazyLock<CalledShotDelay> = LazyLock::new(|| CalledShotDelay::new("1d2"));
        static D4: LazyLock<CalledShotDelay> = LazyLock::new(|| CalledShotDelay::new("1d4p"));
        static TWO_D4: LazyLock<CalledShotDelay> = LazyLock::new(|| CalledShotDelay::new("2d4p"));
        static FOUR_D4: LazyLock<CalledShotDelay> =
            LazyLock::new(|| CalledShotDelay::new(CALLED_SHOT_DECEPTIVE_DEFENDER_DELAY_EXPR));

        match self {
            Self::DeceptiveDefender => &FOUR_D4,
            Self::Unopposed(CalledShotDelayProfile::PrecisionAiming) => &D2,
            Self::Unopposed(CalledShotDelayProfile::PrecisionCombatant) => &D4,
            Self::Unopposed(CalledShotDelayProfile::Standard) | Self::Countered => {
                if is_ranged { &D4 } else { &TWO_D4 }
            }
        }
    }

    pub fn defense_bonus(self) -> i32 {
        if self == Self::DeceptiveDefender { 4 } else { 0 }
    }

    pub fn precision_threshold(self, armor_bonus: i32, attacker_bonus: i32) -> i32 {
        let armor_bonus = armor_bonus.max(1);
        if self == Self::Countered {
            return armor_bonus;
        }
        // The attacker's bonus is expressed relative to the ordinary medium armor bonus.
        (armor_bonus.saturating_mul(attacker_bonus.max(1)) / 8).max(1)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ManeuverProfile {
    pub hold_at_bay: bool,
    pub called_shot: bool,
    pub called_shot_defense_bonus: i32,
    pub called_shot_defense_penalty: i32,
    pub called_shot_delay_profile: CalledShotDelayProfile,
    pub called_shot_deceptive_defender: bool,
    pub called_shot_target_defense_bonus_base: i32,
    pub power_attack: bool,
    pub aggressive_attack: bool,
    pub charge: bool,
    pub ready_against_charge: bool,
    pub tactical_move: bool,
    pub fight_defensively: bool,
    pub fight_defensively_attack_penalty: i32,
    pub fight_defensively_defense_bonus: i32,
    pub full_parry: bool,
    pub give_ground: bool,
    pub scamper_back: bool,
    pub fighting_withdrawal: bool,
    pub flee: bool,
    pub mounted: bool,
    pub mounted_combat: super::MountedCombatConfig,
    pub defensive_dualwielding: bool,
    pub offensive_dualwielding: bool,
    pub offensive_dualwielding_defense_penalty: bool,
    pub dualwield_offhand_damage_penalty: i32,
    pub dualwield_primary_recovery_penalty: f32,
    pub dualwield_secondary_recovery_penalty: f32,
    pub storm_of_blades: bool,
    pub passive: bool,
}

impl Default for ManeuverProfile {
    fn default() -> Self {
        Self {
            hold_at_bay: false,
            called_shot: false,
            called_shot_defense_bonus: 8,
            called_shot_defense_penalty: 4,
            called_shot_delay_profile: CalledShotDelayProfile::Standard,
            called_shot_deceptive_defender: false,
            called_shot_target_defense_bonus_base: 8,
            power_attack: false,
            aggressive_attack: false,
            charge: false,
            ready_against_charge: false,
            tactical_move: false,
            fight_defensively: false,
            fight_defensively_attack_penalty: 0,
            fight_defensively_defense_bonus: 0,
            full_parry: false,
            give_ground: false,
            scamper_back: false,
            fighting_withdrawal: false,
            flee: false,
            mounted: false,
            mounted_combat: super::MountedCombatConfig::default(),
            defensive_dualwielding: false,
            offensive_dualwielding: false,
            offensive_dualwielding_defense_penalty: false,
            dualwield_offhand_damage_penalty: -2,
            dualwield_primary_recovery_penalty: 2.0,
            dualwield_secondary_recovery_penalty: 2.0,
            storm_of_blades: false,
            passive: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OffenseProfile {
    pub attack_bonus: i32,
    pub attack_bonus_base: i32,
    pub strength_damage: i32,
    pub strength_damage_base: i32,
    pub unarmed_damage_bonus: i32,
    pub weapon: Arc<WeaponProfile>,
    pub offhand: Option<OffhandProfile>,
}

#[derive(Clone, Debug)]
pub struct OffhandProfile {
    pub attack_bonus: i32,
    pub strength_damage: i32,
    pub weapon: Arc<WeaponProfile>,
}

#[derive(Clone, Debug)]
pub struct DefenseProfile {
    pub weapon_penetrates_early: bool,
    pub shield_penetrates_early: bool,
    pub covered_crit_reduction: i32,
    pub defense_mod: i32,
    pub ranged_defense_mod: i32,
    pub dex_defense_bonus: i32,
    pub feat_of_agility: i32,
    pub armor_feat_of_agility_penalty: i32,
    pub precognition: bool,
    pub prescience: bool,
    pub eyesmite: bool,
    pub armor_dr: i32,
    pub natural_dr: i32,
    /// Physical size, before Stout/Sturdy and temporary knock-back modifiers.
    pub is_medium_sized: bool,
    pub knockback_step: i32,
    pub armor_is_heavy: bool,
    pub shield_name: Option<String>,
    pub shield_defense_bonus: i32,
    pub shield_dr: i32,
    pub shield_cover_value: Option<i32>,
    pub shield_breakage: Option<[ShieldBreakageStep; 4]>,
}

#[derive(Clone, Copy, Debug)]
pub struct MobilityProfile {
    pub move_speed: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Vitals {
    pub max_hp: i32,
    pub infinite_hp: bool,
    pub constitution: u8,
    pub drain_resistance: i32,
    pub threshold_of_pain: i32,
    pub trauma_die_sides: i32,
    pub trauma_die_penetrating: bool,
}

#[derive(Clone, Debug)]
pub struct CombatantSheet {
    pub name: String,
    pub offense: OffenseProfile,
    pub defense: DefenseProfile,
    pub mobility: MobilityProfile,
    pub vitals: Vitals,
    pub maneuvers: ManeuverProfile,
    pub modifiers: ModifierStack,
}

#[derive(Clone, Debug)]
pub struct CombatantState {
    pub(super) prepared: Option<Arc<super::prepared_fighter::PreparedFighter>>,
    pub weapon_setup: super::WeaponSetupState,
    pub arborite: super::ArboriteState,
    pub assassination: super::AssassinationState,
    pub attack_events: u64,
    pub magic: super::magic::MagicState,
    pub hp: i32,
    pub next_attack_time_primary: Option<f32>,
    pub next_attack_time_secondary: Option<f32>,
    pub defense_plus_four_ready: bool,
    // Persists across recovery, tactical profile changes and equipment draws.
    pub(super) weapon_defense_spent: bool,
    pub moved_last_tick: bool,
    pub whistling_wind_running: bool,
    pub whistling_wind_next_attack_penalty: bool,
    pub charge_distance_ft: f32,
    pub charge_target_idx: Option<usize>,
    pub charge_attacks: u32,
    pub saw_trauma: bool,
    pub max_knockback_ft: f32,
    pub max_crit_hit_dealt: i32,
    pub max_noncrit_hit_dealt: i32,
    pub max_shield_hit_dealt: i32,
    pub total_hp_damage_dealt: u32,
    pub total_hp_damage_taken: u32,
    pub total_damage_rolled_dealt: i64,
    pub total_damage_landed_dealt: i64,
    pub damage_rolls_dealt: u32,
    pub total_shield_damage_dealt: u32,
    pub total_shield_damage_taken: u32,
    pub shield_blocks_taken: u32,
    pub total_shield_breaks_taken: u32,
    pub total_shield_hits_survived_before_break: u32,
    pub total_instakills_dealt: u32,
    pub total_eyes_smote: u32,
    pub total_trauma_seconds_suffered: u32,
    pub total_knockback_inflicted_ft: f32,
    pub total_knockback_taken_ft: f32,
    pub charge_started_within_20ft: bool,
    pub charge_threshold_started_within_20ft: bool,
    pub trauma_remaining_seconds: i32,
    pub knockback_immobile_seconds: i32,
    pub knockback_applied_this_tick: bool,
    pub shield_intact: bool,
    pub precognition_space_available: bool,
    pub(super) duel_escape: Option<super::movement::DuelEscape>,
    pub has_attacked: bool,
    pub armeroci_opening_strike_available: bool,
    pub regenstat_stacks: i32,
    pub returner_counter_available: bool,
    pub returner_skip_opening_attack: bool,
    pub returner_double_counter_ready: bool,
    pub three_mountains_hit_streak: i32,
    pub force_trauma_roll_20: bool,
    pub deceptive_defender_seen_attackers: Vec<usize>,
    seen_attackers_mask: u64,
    pub tactical_give_ground_defense_bonus: i32,
    pub tactical_next_attack_penalty: i32,
    /// The retreat actually taken against this attack (true = Scamper Back).
    pub tactical_retreat: Option<bool>,
    pub aggressive_defense_pending: bool,
    pub aggressive_maneuvers_locked: bool,
    pub streamline_averages_incoming_damage: bool,
    /// Refreshed from living enemy auras and current arena positions.
    pub intimidated: bool,
    pub activated_style_ids: Vec<String>,
    pub(super) normal_tactical_profile_installed: bool,
    pub active_effects: ActiveEffects,
    pub cache: CombatantCache,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TacticalProfileKey {
    pub style_ids: Vec<String>,
    pub use_jab: bool,
    pub fight_defensively_penalty: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct CombatantTacticalProfile {
    pub key: TacticalProfileKey,
    pub sheet: CombatantSheet,
    pub weapon_group: String,
    pub armor_type: String,
}

#[derive(Clone, Debug)]
pub struct Combatant {
    pub nearhuman_biped: bool,
    pub assassination_reduction: u8,
    pub weapon_setups: Option<Arc<super::WeaponSetups>>,
    pub arborite: super::ArboriteProfile,
    pub magic: super::magic::MagicProfile,
    pub sheet: CombatantSheet,
    pub state: CombatantState,
    pub team_id: u8,
    /// Spatial resolution of the host engine: exact reach in duels, one cell in squads.
    pub melee_reach_floor_ft: f32,
    pub tactical_policy: TacticalPolicy,
    pub tactical_profiles: Arc<[CombatantTacticalProfile]>,
    pub active_style_ids: Vec<String>,
    pub active_fight_defensively_penalty: Option<i32>,
    pub last_tactical_directive: Option<String>,
    pub weapon_group: String,
    pub armor_type: String,
}

#[derive(Clone, Copy, Debug)]
pub struct ShieldBreakageStep {
    pub threshold: i32,
    pub save_mod: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct CombatEvent {
    pub time: u32,
    pub attacker_idx: usize,
    pub defender_idx: usize,
    pub kind: CombatEventKind,
}

#[derive(Clone, Debug)]
pub enum CombatEventKind {
    Spell(super::magic::SpellEvent),
    Attack(AttackEvent),
    KnockAside(KnockAsideEvent),
    Tactical(TacticalEvent),
}

#[derive(Clone, Debug)]
pub struct TacticalEvent {
    pub rule_index: Option<usize>,
    pub action: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct AttackRollBreakdown {
    /// Sorted, with the automated choice first. Both faces remain available for table play.
    pub fumble_rolls: Option<[u16; 2]>,
    pub attack_die: i32,
    pub defense_die: i32,
    /// Twin Vigil keeps the higher die in defense_die. Both share one set of modifiers.
    pub other_defense_die: Option<i32>,
    pub attack_bonus: i32,
    pub range_mod: i32,
    pub defense_base: i32,
    pub weapon_defense_bonus: i32,
    pub shield_defense_bonus: i32,
    pub attack_total: i32,
    pub defense_total: i32,
}

impl AttackRollBreakdown {
    pub fn other_defense_total(&self) -> Option<i32> {
        self.other_defense_die.map(|die| self.defense_total - self.defense_die + die)
    }

    pub(super) fn both_defenses_win(&self) -> bool {
        self.other_defense_total().is_some_and(|lower| lower > self.attack_total)
    }
}

#[derive(Clone, Debug)]
pub struct DamageBreakdown {
    pub rolled_damage: i32,
    pub strength_damage: i32,
    pub raw_damage: i32,
    pub armor_dr: i32,
    pub armor_penetration: i32,
    pub effective_armor_dr: i32,
    pub final_damage: i32,
}

#[derive(Clone, Debug)]
pub struct ShieldDamageBreakdown {
    pub rolled_damage: i32,
    pub strength_damage: i32,
    pub raw_damage: i32,
    pub shield_dr: i32,
    pub armor_dr: i32,
    pub armor_penetration: i32,
    pub effective_armor_dr: i32,
    pub hp_damage: i32,
    pub shield_broken: bool,
}

#[derive(Clone, Debug)]
pub struct CriticalHit {
    pub severity: i32,
    pub extra_dice: i32,
    pub extra_damage: i32,
    pub speed_reset: bool,
    pub trauma_seconds: Option<i32>,
    pub instant_kill: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttackSource {
    #[default]
    Weapon,
    EchoStrike,
}

#[derive(Clone, Debug)]
pub struct AttackEvent {
    pub source: AttackSource,
    pub damage_source: super::DamageSource,
    pub called_shot: bool,
    pub hit: bool,
    pub shield_block: bool,
    pub damage: i32,
    pub shield_damage: i32,
    pub knockback_ft: f32,
    pub hold_at_bay: bool,
    pub is_charge: bool,
    pub is_aggressive: bool,
    pub weapon_slot: WeaponSlot,
    pub use_jab: bool,
    pub is_ranged: bool,
    pub assassination: Option<super::AssassinationEffect>,
    pub trauma_applied: bool,
    pub trauma_seconds: Option<i32>,
    pub roll: AttackRollBreakdown,
    pub damage_breakdown: Option<DamageBreakdown>,
    pub shield_damage_breakdown: Option<ShieldDamageBreakdown>,
    pub defender_hp_after: i32,
    pub critical: Option<CriticalHit>,
}

#[derive(Clone, Debug)]
pub struct KnockAsideRollBreakdown {
    pub attack_die: i32,
    pub defense_die: i32,
    pub attack_bonus: i32,
    pub defense_base: i32,
    pub weapon_defense_bonus: i32,
    pub attack_total: i32,
    pub defense_total: i32,
}

#[derive(Clone, Debug)]
pub struct KnockAsideEvent {
    pub success: bool,
    pub roll: KnockAsideRollBreakdown,
}

impl Default for WeaponProfile {
    fn default() -> Self {
        let damage_expr = "d4p".to_string();
        let damage_expr_cache = DamageExprCache::new(&damage_expr);
        Self {
            attack_penetrates_early: false,
            choose_fumble: false,
            is_iron: false,
            ranged_styles: super::RangedStyleProfile::default(),
            name: "Weapon".to_string(),
            damage_expr,
            damage_expr_cache,
            shield_damage_expr: None,
            shield_damage_expr_cache: None,
            armor_penetration: 0,
            speed: 10.0,
            reach_ft: 1.0,
            range_bands_feet: None,
            built_range: None,
            range_distance_multiplier: 1.0,
            two_hand_grip: false,
            use_jab: false,
            jab_special_expr: None,
            jab_special_expr_cache: None,
            has_weapon: false,
            defense_bonus_always: false,
            uses_projectiles: false,
            material_damage_bonus: 0,
            is_small_weapon: false,
            is_unarmed: false,
            hacking_or_piercing: false,
            force_nonpenetrating_damage: false,
            halve_damage: false,
            ignore_all_dr: false,
            internal_hemorrhage_damage: 0,
            use_close_hit_damage_expr: None,
            use_close_hit_jab_damage_expr_cache: None,
            use_close_hit_damage_expr_cache: None,
            use_close_hit_margin_less_than: 0,
            rose_of_arach: false,
            crit_min_roll: 20,
            crit_min_roll_ranged: None,
            crit_severity_bonus: 0,
            impaler_direction: None,
        }
    }
}

impl Default for OffenseProfile {
    fn default() -> Self {
        Self {
            attack_bonus: 0,
            attack_bonus_base: 0,
            strength_damage: 0,
            strength_damage_base: 0,
            unarmed_damage_bonus: 0,
            weapon: Arc::new(WeaponProfile::default()),
            offhand: None,
        }
    }
}

impl Default for DefenseProfile {
    fn default() -> Self {
        Self {
            defense_mod: 0,
            ranged_defense_mod: 0,
            dex_defense_bonus: 0,
            feat_of_agility: 0,
            weapon_penetrates_early: false,
            shield_penetrates_early: false,
            covered_crit_reduction: 0,
            armor_feat_of_agility_penalty: 0,
            precognition: false,
            prescience: false,
            eyesmite: false,
            armor_dr: 0,
            natural_dr: 0,
            is_medium_sized: true,
            knockback_step: 15,
            armor_is_heavy: false,
            shield_name: None,
            shield_defense_bonus: 0,
            shield_dr: 0,
            shield_cover_value: None,
            shield_breakage: None,
        }
    }
}

impl Default for MobilityProfile {
    fn default() -> Self {
        Self { move_speed: 5.0 }
    }
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            max_hp: 10,
            infinite_hp: false,
            constitution: 10,
            drain_resistance: 0,
            threshold_of_pain: 3,
            trauma_die_sides: 20,
            trauma_die_penetrating: false,
        }
    }
}

impl Default for CombatantSheet {
    fn default() -> Self {
        Self {
            name: "Combatant".to_string(),
            offense: OffenseProfile::default(),
            defense: DefenseProfile::default(),
            mobility: MobilityProfile::default(),
            vitals: Vitals::default(),
            maneuvers: ManeuverProfile::default(),
            modifiers: ModifierStack::default(),
        }
    }
}

impl CombatantState {
    pub(super) fn has_seen_attacker(&self, idx: usize) -> bool {
        if self.magic.quiet && idx < 64 { self.seen_attackers_mask & (1 << idx) != 0 }
        else { self.deceptive_defender_seen_attackers.contains(&idx) }
    }

    pub(super) fn remember_attacker(&mut self, idx: usize) -> bool {
        if self.has_seen_attacker(idx) { return false; }
        if self.magic.quiet && idx < 64 { self.seen_attackers_mask |= 1 << idx; }
        else { self.deceptive_defender_seen_attackers.push(idx); }
        true
    }

    pub(crate) fn movement_spell_defense(&self) -> (i32, f32) {
        if !self.moved_last_tick { return (0, 0.0); }
        self.active_effects.iter().filter(|e| e.remaining_seconds > 0).filter_map(|e| e.movement_defense.as_ref())
            .fold((0, 0.0), |(bonus, distance), m| (bonus + m.melee_bonus, distance + m.ranged_distance))
    }

    pub(crate) fn new(sheet: &CombatantSheet) -> Self {
        let returner_style = sheet.modifiers.apply_i32(0, StatIdI32::FlagReturnerStyle) > 0;
        let armeroci_style = sheet
            .modifiers
            .apply_i32(0, StatIdI32::FlagArmerociPoleStyle)
            > 0;
        let mut active_effects = ActiveEffects::default();
        if sheet.modifiers.apply_i32(0, StatIdI32::FlagChronoblurSpell) > 0 {
            active_effects.push(TemporaryEffect::new(
                CHRONOBLUR_EFFECT_ID,
                crate::core::magic::SpellKind::Chronoblur.catalog_entry().mechanics.as_ref().expect("validated buff").values.duration as i32,
            ));
        }
        if sheet.modifiers.apply_i32(0, StatIdI32::FlagStreamlineSpell) > 0 {
            active_effects.push(TemporaryEffect::new(
                STREAMLINE_EFFECT_ID,
                crate::core::magic::SpellKind::Streamline.catalog_entry().mechanics.as_ref().expect("validated buff").values.duration as i32,
            ));
        }
        let mut state = Self {
            prepared: None,
            attack_events: 0,
            magic: super::magic::MagicState::default(),
            hp: sheet.vitals.max_hp,
            weapon_setup: super::WeaponSetupState::default(),
            arborite: super::ArboriteState::default(),
            assassination: super::AssassinationState::default(),
            next_attack_time_primary: None,
            next_attack_time_secondary: None,
            defense_plus_four_ready: false,
            weapon_defense_spent: false,
            moved_last_tick: false,
            whistling_wind_running: false,
            whistling_wind_next_attack_penalty: false,
            charge_distance_ft: 0.0,
            charge_target_idx: None,
            charge_attacks: 0,
            saw_trauma: false,
            max_knockback_ft: 0.0,
            max_crit_hit_dealt: 0,
            max_noncrit_hit_dealt: 0,
            max_shield_hit_dealt: 0,
            total_hp_damage_dealt: 0,
            total_hp_damage_taken: 0,
            total_damage_rolled_dealt: 0,
            total_damage_landed_dealt: 0,
            damage_rolls_dealt: 0,
            total_shield_damage_dealt: 0,
            total_shield_damage_taken: 0,
            shield_blocks_taken: 0,
            total_shield_breaks_taken: 0,
            total_shield_hits_survived_before_break: 0,
            total_instakills_dealt: 0,
            total_eyes_smote: 0,
            total_trauma_seconds_suffered: 0,
            total_knockback_inflicted_ft: 0.0,
            total_knockback_taken_ft: 0.0,
            charge_started_within_20ft: false,
            charge_threshold_started_within_20ft: false,
            trauma_remaining_seconds: 0,
            knockback_immobile_seconds: 0,
            knockback_applied_this_tick: false,
            shield_intact: sheet.defense.shield_name.is_some(),
            precognition_space_available: false,
            duel_escape: None,
            has_attacked: false,
            armeroci_opening_strike_available: armeroci_style,
            regenstat_stacks: 0,
            returner_counter_available: returner_style,
            returner_skip_opening_attack: returner_style,
            returner_double_counter_ready: false,
            three_mountains_hit_streak: 0,
            force_trauma_roll_20: false,
            deceptive_defender_seen_attackers: Vec::new(),
            seen_attackers_mask: 0,
            tactical_give_ground_defense_bonus: 0,
            tactical_next_attack_penalty: 0,
            tactical_retreat: None,
            aggressive_defense_pending: false,
            aggressive_maneuvers_locked: false,
            streamline_averages_incoming_damage: false,
            intimidated: false,
            activated_style_ids: Vec::new(),
            normal_tactical_profile_installed: false,
            active_effects,
            cache: CombatantCache::default(),
        };
        state.refresh_defense_plus_four_ready(sheet);
        state
    }

    pub(super) fn conditional_weapon_defense_ready(&self, sheet: &CombatantSheet, trauma: i32) -> bool {
        !self.weapon_defense_spent && trauma <= 0 && defense_plus_four_eligible(sheet)
    }

    pub(crate) fn refresh_defense_plus_four_ready(&mut self, sheet: &CombatantSheet) {
        self.defense_plus_four_ready = self.conditional_weapon_defense_ready(sheet, self.trauma_remaining_seconds);
    }

    pub(super) fn record_attack(&mut self) {
        self.has_attacked = true;
        self.weapon_defense_spent = false;
    }

    pub fn add_effect(&mut self, effect: TemporaryEffect) {
        self.active_effects.push(effect);
    }

    pub fn has_active_effect(&self, id: &str) -> bool {
        self.active_effects
            .iter()
            .any(|effect| effect.id == id && effect.remaining_seconds > 0)
    }

    pub(super) fn has_escape_space(&self) -> bool {
        self.duel_escape.map_or(self.precognition_space_available, |escape| escape.destination().is_some())
    }

    pub fn tick_effects(&mut self) {
        self.active_effects.tick();
    }

    pub(crate) fn weapon_cache_mut(&mut self, slot: WeaponSlot) -> &mut WeaponCache {
        match slot {
            WeaponSlot::Primary => &mut self.cache.primary,
            WeaponSlot::Secondary => &mut self.cache.secondary,
        }
    }

    pub fn invalidate_weapon_cache(&mut self, slot: WeaponSlot) {
        match slot {
            WeaponSlot::Primary => self.cache.primary = WeaponCache::default(),
            WeaponSlot::Secondary => self.cache.secondary = WeaponCache::default(),
        }
    }

    pub fn invalidate_range_cache(&mut self, slot: WeaponSlot) {
        let cache = self.weapon_cache_mut(slot);
        cache.max_range = None;
    }

    pub fn invalidate_damage_dice_cache(&mut self, slot: WeaponSlot) {
        let cache = self.weapon_cache_mut(slot);
        cache.damage_dice = None;
        cache.jab_damage_dice = None;
    }

    pub(crate) fn set_next_attack_time(&mut self, slot: WeaponSlot, time: Option<f32>) {
        match slot {
            WeaponSlot::Primary => self.next_attack_time_primary = time,
            WeaponSlot::Secondary => self.next_attack_time_secondary = time,
        }
    }

    pub(crate) fn clear_attack_timers(&mut self) {
        self.next_attack_time_primary = None;
        self.next_attack_time_secondary = None;
    }
}

fn defense_plus_four_eligible(sheet: &CombatantSheet) -> bool {
    let weapon = &sheet.offense.weapon;
    (weapon.two_hand_grip || sheet.maneuvers.defensive_dualwielding)
        && weapon.has_weapon
        && !weapon.defense_bonus_always
}

impl Combatant {
    pub fn new(sheet: CombatantSheet) -> Self {
        Self::new_with_team(sheet, 0)
    }

    pub fn new_with_team(sheet: CombatantSheet, team_id: u8) -> Self {
        let state = CombatantState::new(&sheet);
        Self {
            nearhuman_biped: true,
            assassination_reduction: 0,
            weapon_setups: None,
            arborite: super::ArboriteProfile::default(),
            magic: super::magic::MagicProfile::default(),
            sheet,
            state,
            team_id,
            melee_reach_floor_ft: 0.5,
            tactical_policy: TacticalPolicy::default(),
            tactical_profiles: Arc::from([]),
            active_style_ids: Vec::new(),
            active_fight_defensively_penalty: None,
            last_tactical_directive: None,
            weapon_group: String::new(),
            armor_type: String::new(),
        }
    }

    pub(crate) fn reset_state(&mut self) {
        self.reset_starting_weapon_setup();
        self.state = CombatantState::new(&self.sheet);
        if let Some(setups) = &self.weapon_setups {
            self.state.weapon_setup.active = setups.start_with;
            self.state.weapon_setup.melee_shield_intact = setups.melee.sheet.defense.shield_name.is_some();
        }
        self.state.arborite.compelled = self.arborite.initially_compelled;
        self.state.magic = super::magic::MagicState::new(&self.magic);
        self.state.activated_style_ids = self.active_style_ids.clone();
        self.last_tactical_directive = None;
    }

    pub fn configure_tactical_profiles(
        &mut self,
        policy: TacticalPolicy,
        profiles: Vec<CombatantTacticalProfile>,
        active_style_ids: Vec<String>,
    ) {
        self.state.normal_tactical_profile_installed = false;
        self.tactical_policy = policy;
        self.tactical_profiles = profiles.into();
        self.active_style_ids = active_style_ids;
        self.active_fight_defensively_penalty = None;
        self.state.activated_style_ids = self.active_style_ids.clone();
        let _ = self.activate_tactical_profile(false);
    }

    pub fn activate_tactical_profile(&mut self, use_jab: bool) -> bool {
        self.state.normal_tactical_profile_installed = false;
        let Some(profile) = self.tactical_profiles.iter().find(|profile| {
            profile.key.style_ids == self.active_style_ids
                && profile.key.use_jab == use_jab
                && profile.key.fight_defensively_penalty == self.active_fight_defensively_penalty
                && (!use_jab || profile.sheet.offense.weapon.use_jab)
        }) else {
            return false;
        };
        let called_shot = self.sheet.maneuvers.called_shot;
        let primary_changed = !Arc::ptr_eq(&self.sheet.offense.weapon, &profile.sheet.offense.weapon);
        let secondary_changed = match (&self.sheet.offense.offhand, &profile.sheet.offense.offhand) {
            (Some(current), Some(next)) => !Arc::ptr_eq(&current.weapon, &next.weapon),
            (None, None) => false,
            _ => true,
        };
        self.state.normal_tactical_profile_installed = !use_jab;
        self.sheet = profile.sheet.clone();
        if self.tactical_policy.enabled {
            // A selected called shot persists through temporary Jab/style/stance profiles.
            self.sheet.maneuvers.called_shot = called_shot;
        }
        self.weapon_group.clone_from(&profile.weapon_group);
        self.armor_type.clone_from(&profile.armor_type);
        self.refresh_prepared_sheet();
        if primary_changed {
            self.state.invalidate_weapon_cache(WeaponSlot::Primary);
        }
        if secondary_changed {
            self.state.invalidate_weapon_cache(WeaponSlot::Secondary);
        }
        true
    }

    pub fn tactical_jab_available(&self) -> bool {
        self.tactical_profiles.iter().any(|profile| {
            profile.key.style_ids == self.active_style_ids
                && profile.key.use_jab
                && profile.key.fight_defensively_penalty == self.active_fight_defensively_penalty
                && profile.sheet.offense.weapon.use_jab
        })
    }

    pub fn available_tactical_style_ids(&self) -> Vec<String> {
        let mut styles = Vec::new();
        for profile in self.tactical_profiles.iter() {
            for style_id in &profile.key.style_ids {
                if !styles
                    .iter()
                    .any(|style: &String| style.eq_ignore_ascii_case(style_id))
                {
                    styles.push(style_id.clone());
                }
            }
        }
        styles
    }

    pub fn tactical_style_pair_allowed(&self) -> bool {
        self.tactical_profiles.iter().any(|profile| {
            profile.key.style_ids.len() == 2
                && profile
                    .key
                    .style_ids
                    .iter()
                    .any(|style| style == crate::core::tactics::SHIELD_OF_BLADES_STYLE_ID)
                && profile
                    .key
                    .style_ids
                    .iter()
                    .any(|style| style == crate::core::tactics::STORM_OF_BLADES_STYLE_ID)
        })
    }

    pub fn switch_tactical_style(&mut self, style_ids: Vec<String>) -> bool {
        let style_ids = crate::core::tactics::canonicalize_style_selection(style_ids);
        if self.active_style_ids == style_ids {
            return self.activate_tactical_profile(false);
        }
        let key = TacticalProfileKey {
            style_ids: style_ids.clone(),
            use_jab: false,
            fight_defensively_penalty: self.active_fight_defensively_penalty,
        };
        let Some(profile) = self
            .tactical_profiles
            .iter()
            .find(|profile| profile.key == key)
        else {
            return false;
        };

        let first_activation = style_ids.iter().any(|style_id| {
            !self
                .state
                .activated_style_ids
                .iter()
                .any(|active| active.eq_ignore_ascii_case(style_id))
        });
        self.active_style_ids = style_ids.clone();
        self.state.normal_tactical_profile_installed = true;
        self.sheet = profile.sheet.clone();
        self.weapon_group = profile.weapon_group.clone();
        self.armor_type = profile.armor_type.clone();
        self.refresh_prepared_sheet();
        self.state.regenstat_stacks = 0;
        self.state.returner_counter_available = false;
        self.state.returner_skip_opening_attack = false;
        self.state.returner_double_counter_ready = false;
        self.state.three_mountains_hit_streak = 0;
        self.state.force_trauma_roll_20 = false;
        self.state.armeroci_opening_strike_available = first_activation
            && self
                .sheet
                .modifiers
                .apply_i32(0, StatIdI32::FlagArmerociPoleStyle)
                > 0;
        if first_activation
            && self
                .sheet
                .modifiers
                .apply_i32(0, StatIdI32::FlagReturnerStyle)
                > 0
        {
            self.state.returner_counter_available = true;
            self.state.returner_skip_opening_attack = true;
        }
        for style_id in style_ids {
            if !self
                .state
                .activated_style_ids
                .iter()
                .any(|active| active.eq_ignore_ascii_case(&style_id))
            {
                self.state.activated_style_ids.push(style_id);
            }
        }
        if self.sheet.defense.shield_name.is_some() && self.state.total_shield_breaks_taken == 0 {
            self.state.shield_intact = true;
        }
        self.state.invalidate_weapon_cache(WeaponSlot::Primary);
        self.state.invalidate_weapon_cache(WeaponSlot::Secondary);
        true
    }

    /// ArmorDr is the combined total (including natural DR). Armor-bypassing
    /// magic retains natural protection such as Tough Hide and Unbreakable.
    pub(crate) fn spell_damage_reduction(&self, affected_by_armor: bool) -> i32 {
        let (stat, base) = if affected_by_armor {
            (StatIdI32::ArmorDr, self.sheet.defense.armor_dr)
        } else {
            (StatIdI32::NaturalDr, self.sheet.defense.natural_dr)
        };
        self.apply_i32(stat, base).max(0)
    }

    fn spell_strength_delta(&self) -> i32 {
        let strongest = self.state.active_effects.iter().filter(|e| e.strength_override.is_some())
            .max_by_key(|e| e.strength_override.unwrap().1);
        let delta = strongest.map_or(0, |e| e.strength_override.unwrap().0 - self.magic.strength_damage);
        let increase = self.state.active_effects.iter().map(|e| u32::from(e.strength_increase)).sum::<u32>();
        if increase == 0 { return delta; }
        let base = strongest.and_then(|e| e.strength_score_override).unwrap_or(self.magic.strength);
        let boosted = self.current_strength();
        delta + crate::character::lookup_strength(&boosted).damage - crate::character::lookup_strength(&base).damage
    }

    pub(crate) fn strength_damage_for_slot(&self, slot: WeaponSlot, base: i32) -> i32 {
        let ignores = match slot { WeaponSlot::Primary => self.magic.primary_ignores_strength, WeaponSlot::Secondary => self.magic.secondary_ignores_strength };
        let delta = if ignores { 0 } else { self.spell_strength_delta() };
        self.apply_i32(StatIdI32::StrengthDamage, base + delta * if self.sheet.maneuvers.power_attack { 2 } else { 1 })
    }

    pub(crate) fn intimidation_penalty(&self) -> i32 {
        if self.state.intimidated { -2 } else { 0 }
    }

    #[inline]
    pub(super) fn combat_flag_active(&self, flag: StatIdI32) -> bool {
        if self.state.active_effects.capabilities().integers & flag.bit() == 0 {
            self.sheet.modifiers.positive_at_zero(flag)
        } else {
            self.apply_i32(flag, 0) > 0
        }
    }

    pub(super) fn tactical_enemy_dr(&self) -> f32 {
        self.apply_i32(StatIdI32::ArmorDr, self.sheet.defense.armor_dr).max(0) as f32
    }

    pub(crate) fn apply_i32(&self, stat: StatIdI32, base: i32) -> i32 {
        let base = if stat == StatIdI32::StrengthDamageBase { base + self.spell_strength_delta() } else { base };
        let mut value = self.sheet.modifiers.apply_i32(base, stat);
        for effect in self.state.active_effects.iter() {
            value = effect.modifiers.apply_i32(value, stat);
        }
        if matches!(stat, StatIdI32::AttackBonus | StatIdI32::AttackBonusBase) {
            value += self.intimidation_penalty();
        }
        value += match stat {
            StatIdI32::StrengthDamage | StatIdI32::StrengthDamageBase => self.ideal_self_bonuses().damage,
            StatIdI32::ArmorDr | StatIdI32::NaturalDr => self.ideal_self_bonuses().damage_reduction,
            _ => 0,
        };
        value
    }

    pub fn ideal_self_bonuses(&self) -> IdealSelfBonuses {
        if self.sheet.modifiers.positive_at_zero(StatIdI32::FlagIdealSelf)
            && self.state.hp >= self.sheet.vitals.max_hp && self.state.hp > 0
        {
            IdealSelfBonuses::for_level(self.magic.level)
        } else {
            IdealSelfBonuses::default()
        }
    }

    pub(crate) fn apply_f32(&self, stat: StatIdF32, base: f32) -> f32 {
        let base = if stat == StatIdF32::StreamlineRadius {
            self.state.active_effects.iter().filter_map(|e| e.average_damage_radius).max_by(f32::total_cmp).unwrap_or(base)
        } else { base };
        let mut value = self.sheet.modifiers.apply_f32(base, stat);
        for effect in self.state.active_effects.iter() {
            value = effect.modifiers.apply_f32(value, stat);
        }
        if stat == StatIdF32::MoveSpeed {
            if self.state.magic.casting.is_some() || self.state.magic.channeling.is_some() {
                value = value.min(5.0);
            }
            if self.state.magic.fatigued()
                && !self.magic.talents.fatigue_penalties().can_run_or_sprint
            {
                value = value.min(10.0);
            }
            value *= self.state.magic.movement_multiplier(self.magic.talents);
        }
        value
    }
}

impl Default for Combatant {
    fn default() -> Self {
        Self::new(CombatantSheet::default())
    }
}

/// Ideal Self's bonuses apply only while completely uninjured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdealSelfBonuses {
    pub damage: i32,
    pub feat_of_strength: i32,
    pub damage_reduction: i32,
}

impl IdealSelfBonuses {
    pub fn for_level(level: u8) -> Self {
        let level = i32::from(level.min(20));
        Self {
            damage: (level / 3 - 1).max(0),
            feat_of_strength: ((2 * level - 7) / 3).max(0),
            damage_reduction: (level / 4 - 1).max(0),
        }
    }
}
