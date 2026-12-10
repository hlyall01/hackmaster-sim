#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use character::{Progression, ProgressionTier, WeaponGroup};
use eframe::egui::{self, Color32, Pos2, Rect};
use egui_plot::{
    GridInput, GridMark, HLine, Legend, Line, Plot, PlotPoint, PlotPoints, Points, Text, VLine,
};
use game_logic::simulation_jobs::{self, DpsConfig, DpsTestResult, JobControl};
use game_logic::npc_progression::{ability_archetypes, ap_archetypes, AbilityChoice, AbilityQuality, NpcMode, WeaponSkill};
use game_logic::{
    ArmorCatalog, ArmorEntry, ArmorId, FighterMasteries, FighterPreset, FighterPresetCatalog, FighterPresetId,
    FighterProgression, NpcPresetCatalog, PlayerConfig, ShieldCatalog, ShieldId, TalentCatalog,
    WeaponCatalog, WeaponHandedness, WeaponId, weapon_group_label,
};
use hackmaster_sim::core::catalog::Catalog;
use hackmaster_sim::core::healing::{Wound, heal_wounds, required_healing_steps};
use hackmaster_sim::core::tactics::{
    MAX_TACTICAL_CONDITIONS, NumericComparison, RelativeComparison, SpeedComparison,
    TacticalAction, TacticalCondition, TacticalPolicy, TacticalPreset, TacticalRule,
    validate_policy,
};
use hackmaster_sim::core::types::{RaceSpec, TalentSelection, TalentSpec};
use hackmaster_sim::ui_widgets::searchable_select;
use hackmaster_sim::{character, data, game_logic, sim};
use sim::{BulkSimResult, SimConfig, SimState};
#[cfg(not(target_arch = "wasm32"))]
#[path = "sim_gui/jobs.rs"]
mod jobs;
#[cfg(target_arch = "wasm32")]
#[path = "sim_gui/web.rs"]
mod jobs;
#[path = "sim_gui/combat_log.rs"]
mod combat_log;
#[path = "sim_gui/fighter_picker.rs"]
mod fighter_picker;
#[path = "sim_gui/masterwork.rs"]
mod masterwork;
#[path = "sim_gui/clipboard.rs"]
mod clipboard;
#[path = "sim_gui/derived_summary.rs"]
mod derived_summary;
#[path = "sim_gui/macros.rs"]
mod macros;
#[cfg(target_arch = "wasm32")]
#[path = "sim_gui/cloud.rs"]
mod cloud;
use jobs::{BackgroundJob, JobKind, JobOutput};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum WeaponIcon {
    Sword,
    Dagger,
    Axe,
    Spear,
    Polearm,
    Bow,
    Crossbow,
    Blunt,
    Lash,
    Basic,
    Double,
    Ensnaring,
    Shield,
    Unarmed,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainTab {
    Simulator,
    DetailedStats,
    Tools,
    FeatureRequests,
}

impl MainTab {
    fn label(self) -> &'static str {
        match self {
            MainTab::Simulator => "Simulator",
            MainTab::DetailedStats => "Detailed Stats",
            MainTab::Tools => "Tools",
            MainTab::FeatureRequests => "Feature requests",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolTab {
    WoundHealing,
    EssenceWounds,
    EgoGeneration,
}

impl ToolTab {
    fn label(self) -> &'static str {
        match self {
            ToolTab::WoundHealing => "Wound Healing",
            ToolTab::EssenceWounds => "Essence Wounds",
            ToolTab::EgoGeneration => "Ego Generation",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayerEditorTab {
    Core,
    Gear,
    CombatManeuvers,
    Misc,
    Talents,
    Magic,
    Derived,
    Tools,
}

impl PlayerEditorTab {
    fn label(self) -> &'static str {
        match self {
            PlayerEditorTab::Core => "Core",
            PlayerEditorTab::Gear => "Gear",
            PlayerEditorTab::CombatManeuvers => "Combat Maneuvers",
            PlayerEditorTab::Misc => "Misc",
            PlayerEditorTab::Talents => "Talents",
            PlayerEditorTab::Magic => "Spells",
            PlayerEditorTab::Derived => "Derived",
            PlayerEditorTab::Tools => "Tools",
        }
    }
}

const PLAYER_EDITOR_TABS: [PlayerEditorTab; 8] = [
    PlayerEditorTab::Core,
    PlayerEditorTab::Gear,
    PlayerEditorTab::CombatManeuvers,
    PlayerEditorTab::Misc,
    PlayerEditorTab::Talents,
    PlayerEditorTab::Magic,
    PlayerEditorTab::Derived,
    PlayerEditorTab::Tools,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum FighterTool { Macros, Tactics, DpsTest, DamagePlot }

impl FighterTool {
    const ALL: [Self; 4] = [Self::Macros, Self::Tactics, Self::DpsTest, Self::DamagePlot];

    fn label(self) -> &'static str {
        match self {
            Self::Macros => "Macros",
            Self::Tactics => "Tactics",
            Self::DpsTest => "DPS Test",
            Self::DamagePlot => "Damage Plot",
        }
    }
}

const FIGHTER_PRESETS_PATH: &str = "data/sim/fighter_presets.json";
const TACTICAL_PRESETS_PATH: &str = "data/sim/tactical_presets.json";
const BULK_SIM_MAX_SECONDS: u32 = u32::MAX;
#[cfg(not(target_arch = "wasm32"))]
const BULK_SIM_WORKERS: usize = 24;
const MAX_START_DISTANCE_FT: f32 = 4_000.0;
const MAX_DAMAGE_PLOT_ITERATIONS: usize = 1_000_000;
const TALENT_TAB_ALL: &str = "All";
const TALENT_TAB_LEARNED: &str = "Learned Talents";
const TALENT_TAB_RACIALS: &str = "Racials";
const WEAPON_GROUP_LABELS: [&str; 13] = [
    "Unarmed",
    "Axes",
    "Basic",
    "Blunt",
    "Bows",
    "Crossbows",
    "Double",
    "Ensnaring",
    "Lashes",
    "Large swords",
    "Small swords",
    "Polearms",
    "Spears",
];

struct TalentFilter {
    category: String,
    search: String,
}

impl Default for TalentFilter {
    fn default() -> Self {
        Self {
            category: TALENT_TAB_ALL.to_owned(),
            search: String::new(),
        }
    }
}

struct SimGuiApp {
    #[cfg(target_arch = "wasm32")]
    cloud: cloud::CloudState,
    macro_panels: [macros::MacroPanel; 2],
    background_job: Option<BackgroundJob>,
    combat_log: combat_log::CombatLogView,
    job_message: Option<String>,
    derived_cache: [Option<DerivedCache>; 2],
    stop_distance_players: Option<[PlayerConfig; 2]>,
    running: bool,
    spell_error: Option<(usize, String)>,
    sim: SimState,
    players: [PlayerConfig; 2],
    player_colors: [Color32; 2],
    weapon_catalog: WeaponCatalog,
    armor_catalog: ArmorCatalog,
    shield_catalog: ShieldCatalog,
    race_catalog: Vec<RaceSpec>,
    talent_catalog: TalentCatalog,
    npc_presets: NpcPresetCatalog,
    fighter_presets: FighterPresetCatalog,
    tactical_presets: Vec<TacticalPreset>,
    tactical_drafts: [TacticalPolicy; 2],
    tactical_preset_indices: [usize; 2],
    tactical_preset_names: [String; 2],
    tactical_messages: [Option<String>; 2],
    tactical_pending_loads: [Option<usize>; 2],
    tactical_confirm_overwrites: [bool; 2],
    tactical_confirm_deletes: [bool; 2],
    time_scale: f32,
    show_player_editor: [bool; 2],
    player_editor_tabs: [PlayerEditorTab; 2],
    fighter_tools: [FighterTool; 2],
    talent_filters: [TalentFilter; 2],
    last_screen_size: egui::Vec2,
    bulk_runs: u32,
    bulk_seed: u64,
    bulk_last_seed: Option<u64>,
    bulk_result: Option<BulkSimResult>,
    bulk_sim_duration: Option<std::time::Duration>,
    dps_attacker_idx: usize,
    dps_defender_idx: usize,
    dps_iterations: u32,
    dps_duration_seconds: u32,
    dps_seed: u64,
    dps_result: Option<DpsTestResult>,
    dps_sim_duration: Option<std::time::Duration>,
    active_tab: MainTab,
    active_tool_tab: ToolTab,
    wound_tool_damage: u32,
    wound_tool_days_until_point_healed: f32,
    wound_tool_days: u32,
    wound_tool_tended: bool,
    wound_tool_fast_healer: bool,
    essence_tool_maximum: u32,
    essence_tool_starting: u32,
    essence_tool_change: i64,
    ego_tool: game_logic::EgoGenerationInput,
    damage_plot_iterations: [String; 2],
    damage_roll_plots: [Option<DamageRollPlotData>; 2],
}

#[derive(Clone, Debug)]
struct DamageRollLine {
    name: String,
    color: Color32,
    points: Vec<[f64; 2]>,
    values: Vec<f64>,
    average: f64,
}

#[derive(Clone, Debug)]
struct DamageRollPlotData {
    lines: Vec<DamageRollLine>,
    iterations: usize,
    x_max: usize,
    y_max: f64,
}

struct DerivedCache {
    copy_line: String,
    clipboard: clipboard::Clipboard,
    player: PlayerConfig,
    opponent: PlayerConfig,
    summary: game_logic::PlayerSummary,
    combatant: sim::Combatant,
    opponent_combatant: sim::Combatant,
    breakdowns: game_logic::DerivedStatBreakdowns,
}

/// Keep the opening view steady until a fighter needs more room on either side.
fn fight_view_tiles(config: SimConfig, positions: [i32; 2]) -> std::ops::Range<f64> {
    let [a, b] = positions.map(f64::from);
    let opening_tiles = f64::from(config.start_distance) / f64::from(config.tile_size_ft.max(0.01));
    let span = opening_tiles.max((b - a).abs()).max(1.0) * 1.5;
    let opening_center = f64::from(config.grid_width - 1) * 0.5;
    let center = opening_center.clamp(a.max(b) - span * 0.4, a.min(b) + span * 0.4);
    center - span * 0.5..center + span * 0.5
}

impl SimGuiApp {
    fn new() -> Self {
        let npc_presets = match data::load_npc_presets("data/npc_presets.json") {
            Ok(presets) => presets,
            Err(err) => {
                eprintln!("Failed to load NPC presets: {err}");
                Catalog::new(Vec::new())
            }
        };
        let (fighter_presets, fighter_load_error) =
            data::load_fighter_presets_recovering(FIGHTER_PRESETS_PATH);
        let (tactical_presets, tactical_load_error) =
            data::load_tactical_presets_recovering(TACTICAL_PRESETS_PATH);
        let warnings = fighter_load_error.into_iter().chain(tactical_load_error.clone())
            .collect::<Vec<_>>();
        let mut app = Self::with_presets(
            npc_presets,
            fighter_presets,
            tactical_presets,
            tactical_load_error,
        );
        if !warnings.is_empty() {
            app.job_message = Some(warnings.join(" "));
        }
        app
    }

    fn with_presets(
        npc_presets: NpcPresetCatalog,
        fighter_presets: FighterPresetCatalog,
        tactical_presets: Vec<TacticalPreset>,
        tactical_load_error: Option<String>,
    ) -> Self {
        let (weapon_catalog, armor_catalog, shield_catalog) = data::load_catalogs()
            .unwrap_or_else(|err| panic!("Failed to load JSON catalogs: {err}"));
        let talent_catalog = match data::load_talents(data::TALENTS_PATH) {
            Ok(talents) => talents,
            Err(err) => {
                if cfg!(debug_assertions) {
                    panic!("Failed to load talents: {err}");
                }
                eprintln!("Failed to load talents: {err}");
                Catalog::new(Vec::new())
            }
        };
        let race_catalog = match data::load_races("data/races.json") {
            Ok(races) => races,
            Err(err) => {
                eprintln!("Failed to load races: {err}");
                Vec::new()
            }
        };
        let sim = SimState::new(SimConfig::new(200.0, 1.0));
        let weapon_a = weapon_catalog
            .id_from_index(1)
            .or_else(|| weapon_catalog.first_id())
            .unwrap_or(WeaponId::new(0));
        let weapon_b = weapon_catalog
            .id_from_index(2)
            .or_else(|| weapon_catalog.first_id())
            .unwrap_or(WeaponId::new(0));
        let mut app = Self {
            #[cfg(target_arch = "wasm32")]
            cloud: Default::default(),
            background_job: None,
            combat_log: Default::default(),
            job_message: None,
            derived_cache: [None, None],
            macro_panels: Default::default(),
            stop_distance_players: None,
            running: false,
            spell_error: None,
            sim,
            players: [
                PlayerConfig::new("Arthur Du Randt", weapon_a),
                PlayerConfig::new("Volfango Drakos", weapon_b),
            ],
            player_colors: [
                Color32::from_rgb(214, 93, 69),
                Color32::from_rgb(70, 140, 210),
            ],
            weapon_catalog,
            armor_catalog,
            shield_catalog,
            race_catalog,
            talent_catalog,
            npc_presets,
            fighter_presets,
            tactical_presets,
            tactical_drafts: [TacticalPolicy::default(), TacticalPolicy::default()],
            tactical_preset_indices: [0, 0],
            tactical_preset_names: [String::new(), String::new()],
            tactical_messages: [tactical_load_error.clone(), tactical_load_error],
            tactical_pending_loads: [None, None],
            tactical_confirm_overwrites: [false, false],
            tactical_confirm_deletes: [false, false],
            time_scale: 1.0,
            show_player_editor: [false, false],
            player_editor_tabs: [PlayerEditorTab::Core, PlayerEditorTab::Core],
            fighter_tools: [FighterTool::DpsTest; 2],
            talent_filters: Default::default(),
            last_screen_size: egui::vec2(0.0, 0.0),
            bulk_runs: 1000,
            bulk_seed: 1,
            bulk_last_seed: None,
            bulk_result: None,
            bulk_sim_duration: None,
            dps_attacker_idx: 0,
            dps_defender_idx: 1,
            dps_iterations: 1000,
            dps_duration_seconds: 60,
            dps_seed: 1,
            dps_result: None,
            dps_sim_duration: None,
            active_tab: MainTab::Simulator,
            active_tool_tab: ToolTab::WoundHealing,
            wound_tool_damage: 7,
            wound_tool_days_until_point_healed: required_healing_steps(7, false) as f32 / 4.0,
            wound_tool_days: 1,
            wound_tool_tended: true,
            wound_tool_fast_healer: false,
            essence_tool_maximum: 1000,
            essence_tool_starting: 500,
            essence_tool_change: 0,
            ego_tool: game_logic::EgoGenerationInput {
                maximum: 1000.0,
                current: 0.0,
                days: 7,
                wisdom: 10,
                charisma: 10,
            },
            damage_plot_iterations: ["10000".to_string(), "10000".to_string()],
            damage_roll_plots: [None, None],
        };
        let starting_arthur = cfg!(target_arch = "wasm32").then(data::bundled_arthur_preset);
        app.apply_default_fighter_preset(0, "Arthur Du Randt", starting_arthur.as_ref());
        app.apply_default_fighter_preset(1, "Volfango Drakos", None);
        app.tactical_drafts = [
            app.players[0].tactical_policy.clone(),
            app.players[1].tactical_policy.clone(),
        ];
        app.reset_positions();
        app
    }

    fn apply_default_fighter_preset(
        &mut self,
        idx: usize,
        name: &str,
        bundled: Option<&FighterPreset>,
    ) {
        let saved_id = self.fighter_presets
            .entries()
            .iter()
            .position(|preset| preset.name.eq_ignore_ascii_case(name))
            .and_then(|index| self.fighter_presets.id_from_index(index))
            .or_else(|| bundled.map(|preset| self.fighter_presets.push(preset.clone())));
        let saved = saved_id.and_then(|id| self.fighter_presets.get(id));
        let Some(preset) = bundled.or(saved) else { return };

        let player = &mut self.players[idx];
        apply_fighter_preset(
            player,
            preset,
            &self.weapon_catalog,
            &self.armor_catalog,
            &self.shield_catalog,
            &self.race_catalog,
        );
        player.npc_preset = None;
        // A different same-name save remains selectable and must not be bound to this fighter.
        if bundled.is_some() && saved != Some(preset) {
            player.fighter_preset = None;
        } else {
            player.fighter_preset = saved_id;
        }
        if idx == 0 {
            self.ego_tool.use_fighter_preset(preset);
        }
    }

    fn reset_positions(&mut self) {
        self.combat_log.clear();
        self.spell_error = None;
        self.sanitize_players();
        let combatants = game_logic::build_combatants(
            &self.players,
            &self.weapon_catalog,
            &self.armor_catalog,
            &self.shield_catalog,
            &self.npc_presets,
            &self.talent_catalog,
        );
        self.sim.reset_with_combatants(combatants);
    }

    fn prepare_to_advance(&mut self) {
        // Initial character edits still need a rebuild, but an action queued
        // at second zero is already part of the fight and must survive Start.
        let has_spell_action = self.sim.combatants.iter()
            .any(|actor| actor.state.magic.last_cast_at.is_some());
        if self.sim.done || (self.sim.elapsed_seconds == 0 && !has_spell_action) {
            self.reset_positions();
        }
    }

    fn handle_spell_action(&mut self, caster: usize, action: game_logic::SpellAction) {
        let result = game_logic::apply_spell_action(&mut self.sim, caster, action);
        self.spell_error = result.err().map(|error| (caster, error.to_string()));
    }

    fn start_job(&mut self, kind: JobKind) -> bool {
        if self.background_job.is_some() {
            self.job_message = Some(
                "A calculation is already running. Cancel it or wait for it to finish.".into(),
            );
            return false;
        }
        self.sanitize_players();
        self.refresh_stop_distance();
        self.job_message = None;
        self.background_job = Some(BackgroundJob::spawn(self, kind));
        true
    }

    fn run_bulk_sim(&mut self) {
        let seed = self.bulk_seed;
        if self.start_job(JobKind::Bulk {
            runs: self.bulk_runs,
            seed,
        }) {
            self.bulk_seed = seed.wrapping_add(1).max(1);
        }
    }

    fn run_dps_test(&mut self) {
        self.dps_attacker_idx = self.dps_attacker_idx.min(1);
        self.dps_defender_idx = 1 - self.dps_attacker_idx;
        self.dps_iterations = self.dps_iterations.max(1);
        self.dps_duration_seconds = self.dps_duration_seconds.max(1);
        let request = DpsConfig {
            attacker_idx: self.dps_attacker_idx,
            iterations: self.dps_iterations,
            duration_seconds: self.dps_duration_seconds,
            seed: self.dps_seed,
        };
        if self.start_job(JobKind::Dps(request)) {
            self.dps_seed = self.dps_seed.wrapping_add(1).max(1);
        }
    }

    fn refresh_stop_distance(&mut self) {
        if self.stop_distance_players.as_ref() != Some(&self.players) {
            self.sim.config.stop_distance = game_logic::stop_distance_for_players(
                &self.players,
                &self.weapon_catalog,
                &self.talent_catalog,
            );
            self.stop_distance_players = Some(self.players.clone());
        }
    }

    fn poll_job(&mut self) {
        let Some(job) = self.background_job.as_ref() else {
            return;
        };
        if !job.control.keep_running(job.control.completed()) {
            self.background_job = None;
            self.job_message = Some("Calculation cancelled.".into());
            return;
        }
        let message = match job.receiver.try_recv() {
            Ok(message) => message,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("Calculation stopped unexpectedly.".into())
            }
        };
        let job = self.background_job.take().unwrap();
        if !job.control.keep_running(job.control.completed()) {
            self.job_message = Some("Calculation cancelled.".into());
            return;
        }
        if job.players != self.players || job.start_distance != self.sim.config.start_distance {
            self.job_message = Some("Fighter settings changed during the calculation. Run it again to use the new settings.".into());
            return;
        }
        match message {
            Ok((Some(JobOutput::Bulk(result, seed)), elapsed)) => {
                self.bulk_result = Some(*result);
                self.bulk_sim_duration = Some(elapsed);
                self.bulk_last_seed = Some(seed);
            }
            Ok((Some(JobOutput::Dps(result)), elapsed)) => {
                self.dps_result = Some(result);
                self.dps_sim_duration = Some(elapsed);
            }
            Ok((Some(JobOutput::Plot(idx, result)), _)) => {
                self.damage_roll_plots[idx] = Some(DamageRollPlotData {
                    lines: result
                        .lines
                        .into_iter()
                        .enumerate()
                        .map(|(hand, line)| DamageRollLine {
                            name: line.name,
                            color: if hand == 0 {
                                Color32::from_rgb(214, 93, 69)
                            } else {
                                Color32::from_rgb(70, 140, 210)
                            },
                            points: line.points,
                            values: line.values,
                            average: line.average,
                        })
                        .collect(),
                    iterations: result.iterations,
                    x_max: result.x_max,
                    y_max: result.y_max,
                });
            }
            Ok((None, _)) => self.job_message = Some("Calculation cancelled.".into()),
            Err(error) => self.job_message = Some(error),
        }
    }

    fn sanitize_players(&mut self) {
        for player in &mut self.players {
            game_logic::sanitize_player_ids(
                player,
                &self.weapon_catalog,
                &self.armor_catalog,
                &self.shield_catalog,
                &self.talent_catalog,
            );
        }
    }

    fn update_sim(&mut self, dt: f32) {
        if !self.running {
            return;
        }
        self.sim.update(dt);
        if self.sim.done {
            self.running = false;
        }
    }

    fn draw_arena(&self, ui: &mut egui::Ui, rect: Rect) {
        let padding = 20.0;
        if rect.width() <= padding * 2.0 || rect.height() <= 0.0 {
            return;
        }
        if self.sim.actors.len() < 2 {
            return;
        }
        let bg = ui.style().visuals.panel_fill;
        ui.painter().rect_filled(rect, 0.0, bg);
        let hud_bottom = self.draw_hud(ui, rect, padding);
        self.draw_timeline(ui, rect, padding, hud_bottom + 25.0);
        let painter = ui.painter();
        let ground_y = rect.center().y + rect.height() * 0.15;
        let left = rect.left() + padding;
        let right = rect.right() - padding;
        let arena_width = (right - left).max(1.0);
        let positions = [self.sim.actors[0].position.x, self.sim.actors[1].position.x];
        let view = fight_view_tiles(self.sim.config, positions);
        let span = view.end - view.start;
        let screen_x = |tile: f64| left + ((tile - view.start) / span) as f32 * arena_width;
        let ground = (2.0, Color32::from_gray(80));
        painter.line_segment([Pos2::new(left, ground_y), Pos2::new(right, ground_y)], ground);
        // World-fixed ground marks make movement visible while the camera pans.
        let spacing = 2.0_f64.powf((span / 8.0).log2().ceil());
        let first_mark = (view.start / spacing).ceil() * spacing;
        for i in 0..=8 {
            let tile = first_mark + f64::from(i) * spacing;
            if tile > view.end { break; }
            let x = screen_x(tile);
            painter.line_segment([Pos2::new(x, ground_y), Pos2::new(x, ground_y + 4.0)], ground);
        }
        let [mut x0, mut x1] = positions.map(|x| screen_x(f64::from(x)));
        let gap = (x1 - x0).abs();
        let min_gap = 28.0_f32.min(arena_width);
        if gap < min_gap {
            let dir = if x1 >= x0 { 1.0 } else { -1.0 };
            if self.sim.combatants[0].sheet.offense.weapon.reach_ft
                >= self.sim.combatants[1].sheet.offense.weapon.reach_ft
            {
                x1 = x0 + dir * min_gap;
            } else {
                x0 = x1 - dir * min_gap;
            }
        }

        let shift = (left - x0.min(x1)).max(0.0) - (x0.max(x1) - right).max(0.0);
        x0 += shift;
        x1 += shift;
        let fighter_positions = [(0usize, x0, 1.0_f32), (1usize, x1, -1.0_f32)];
        for (idx, x, facing) in fighter_positions {
            let combatant = &self.sim.combatants[idx];
            let player = &self.players[idx];
            let player_color = self.player_colors[idx];
            let knocked_back = combatant.state.knockback_immobile_seconds > 0;
            let downed = combatant.state.hp <= 0 || combatant.state.trauma_remaining_seconds > 0;
            let weapon_icon = self
                .weapon_catalog
                .get(player.weapon_id)
                .map(|weapon| weapon_icon_kind(weapon.group))
                .unwrap_or(WeaponIcon::Other);
            self.draw_person(
                painter,
                Pos2::new(x, ground_y),
                facing,
                player_color,
                downed,
                knocked_back,
                weapon_icon,
                player.mounted,
            );
            if knocked_back && !downed {
                painter.text(
                    Pos2::new(x, ground_y - 56.0),
                    egui::Align2::CENTER_CENTER,
                    "knocked down",
                    egui::TextStyle::Small.resolve(ui.style()),
                    Color32::from_rgb(230, 160, 90),
                );
            }
        }
    }

    fn draw_hud(&self, ui: &mut egui::Ui, rect: Rect, padding: f32) -> f32 {
        let painter = ui.painter();
        let left = rect.left() + padding;
        let right = rect.right() - padding;
        let y = rect.top() + padding * 0.5;
        let total_width = (right - left).max(1.0);
        let bar_height = 10.0;
        let gap = 16.0;
        let bar_width = (total_width - gap).max(1.0) * 0.5;

        for (idx, player) in self.players.iter().enumerate() {
            let player_color = self.player_colors[idx];
            let hp = self.sim.combatants[idx].state.hp.max(0) as f32;
            let max_hp = self.sim.combatants[idx].sheet.vitals.max_hp.max(1) as f32;
            let hp_ratio = (hp / max_hp).clamp(0.0, 1.0);
            let bar_x = if idx == 0 { left } else { right - bar_width };
            let bg_rect =
                Rect::from_min_size(Pos2::new(bar_x, y), egui::vec2(bar_width, bar_height));
            painter.rect_filled(bg_rect, 3.0, Color32::from_gray(40));
            let fill_width = bar_width * hp_ratio;
            let fill_x = if idx == 0 {
                bar_x
            } else {
                bar_x + (bar_width - fill_width)
            };
            let fill_rect =
                Rect::from_min_size(Pos2::new(fill_x, y), egui::vec2(fill_width, bar_height));
            painter.rect_filled(fill_rect, 3.0, player_color);
            let name_x = if idx == 0 { bar_x } else { bar_x + bar_width };
            let align = if idx == 0 {
                egui::Align2::LEFT_CENTER
            } else {
                egui::Align2::RIGHT_CENTER
            };
            painter.text(
                Pos2::new(name_x, y - 4.0),
                align,
                &player.name,
                egui::TextStyle::Body.resolve(ui.style()),
                Color32::from_gray(220),
            );
        }
        y + bar_height
    }

    fn draw_timeline(&self, ui: &mut egui::Ui, rect: Rect, padding: f32, y: f32) {
        let painter = ui.painter();
        let left = rect.left() + padding;
        let right = rect.right() - padding;
        if right <= left {
            return;
        }

        let horizon = 8.0;
        let now = self.sim.elapsed_seconds as f32;
        let scale = (right - left) / horizon;
        let line_color = Color32::from_gray(70);
        painter.line_segment([Pos2::new(left, y), Pos2::new(right, y)], (2.0, line_color));

        for tick in 0..=8 {
            let x = left + tick as f32 * scale;
            let tick_h = if tick % 2 == 0 { 6.0 } else { 4.0 };
            painter.line_segment(
                [Pos2::new(x, y - tick_h), Pos2::new(x, y + tick_h)],
                (1.0, line_color),
            );
        }

        for (idx, _) in self.players.iter().enumerate() {
            let player_color = self.player_colors[idx];
            if let Some(next) = self.sim.combatants[idx].state.next_attack_time_primary {
                let t = (next - now).max(0.0).min(horizon);
                let x = left + t * scale;
                let pos = Pos2::new(x, y - 14.0);
                painter.circle_filled(pos, 6.0, player_color);
            }
            if let Some(next) = self.sim.combatants[idx].state.next_attack_time_secondary {
                let secondary_color = Color32::from_rgb(
                    ((player_color.r() as u16 + 255) / 2) as u8,
                    ((player_color.g() as u16 + 255) / 2) as u8,
                    ((player_color.b() as u16 + 255) / 2) as u8,
                );
                let t = (next - now).max(0.0).min(horizon);
                let x = left + t * scale;
                let pos = Pos2::new(x, y - 4.0);
                painter.circle_filled(pos, 4.0, secondary_color);
            }
        }
    }

    fn draw_person(
        &self,
        painter: &egui::Painter,
        base: Pos2,
        facing: f32,
        color: Color32,
        downed: bool,
        knocked_back: bool,
        weapon_icon: WeaponIcon,
        mounted: bool,
    ) {
        let head_color = color;
        let body_color = Color32::from_gray(230);
        let stroke = (2.0, body_color);

        if downed || knocked_back {
            let torso_start = Pos2::new(base.x - facing * 2.0, base.y - 4.0);
            let torso_end = Pos2::new(base.x + facing * 16.0, base.y - 4.0);
            let head = Pos2::new(base.x + facing * 22.0, base.y - 6.0);
            painter.line_segment([torso_start, torso_end], stroke);
            painter.line_segment(
                [torso_start, Pos2::new(base.x - facing * 6.0, base.y - 1.0)],
                stroke,
            );
            painter.line_segment(
                [torso_start, Pos2::new(base.x + facing * 4.0, base.y - 10.0)],
                stroke,
            );
            painter.circle_filled(head, 6.0, head_color);
            painter.line_segment(
                [torso_end, Pos2::new(base.x + facing * 10.0, base.y - 12.0)],
                stroke,
            );
            draw_weapon_icon(
                painter,
                Pos2::new(base.x + facing * 6.0, base.y - 10.0),
                facing,
                weapon_icon,
            );
            return;
        }

        if mounted {
            self.draw_mounted_person(painter, base, facing, head_color, weapon_icon);
            return;
        }

        let head = Pos2::new(base.x, base.y - 34.0);
        let neck = Pos2::new(base.x, base.y - 26.0);
        let torso = Pos2::new(base.x, base.y - 14.0);
        painter.circle_filled(head, 6.5, head_color);
        painter.line_segment([neck, torso], stroke);
        painter.line_segment([torso, Pos2::new(base.x - 6.0, base.y - 2.0)], stroke);
        painter.line_segment([torso, Pos2::new(base.x + 6.0, base.y - 2.0)], stroke);
        let arm_start = Pos2::new(base.x, base.y - 22.0);
        let arm_end = Pos2::new(base.x + facing * 12.0, base.y - 18.0);
        painter.line_segment([arm_start, arm_end], stroke);
        draw_weapon_icon(painter, arm_end, facing, weapon_icon);
    }

    fn draw_mounted_person(
        &self,
        painter: &egui::Painter,
        base: Pos2,
        facing: f32,
        rider_color: Color32,
        weapon_icon: WeaponIcon,
    ) {
        let scale = 3.0_f32;
        let pt = |dx: f32, dy: f32| Pos2::new(base.x + facing * dx * scale, base.y + dy * scale);

        let horse_line = Color32::from_rgb(205, 176, 136);
        let horse_accent = Color32::from_rgb(140, 113, 84);
        let outline = (2.2, horse_line);
        let leg_stroke = (2.3, horse_line);

        // Large line-art horse body outline with an explicit neck silhouette.
        let rump = pt(-21.0, -17.0);
        let croup = pt(-14.0, -21.2);
        let back_mid = pt(-6.0, -23.3);
        let withers = pt(1.5, -24.5);
        let neck_crest = pt(10.5, -29.0);
        let poll = pt(17.2, -30.2);
        let forehead = pt(21.0, -29.2);
        let nose_bridge = pt(27.0, -26.8);
        let muzzle_tip = pt(31.4, -23.6);
        let chin = pt(29.4, -19.8);
        let jaw = pt(23.0, -17.9);
        let throat_latch = pt(16.6, -19.6);
        let neck_base_front = pt(10.8, -21.8);
        let chest = pt(7.8, -17.7);
        let belly_front = pt(5.0, -14.0);
        let belly_mid = pt(-4.8, -13.2);
        let belly_rear = pt(-15.5, -14.2);

        painter.line_segment([rump, croup], outline);
        painter.line_segment([croup, back_mid], outline);
        painter.line_segment([back_mid, withers], outline);
        painter.line_segment([withers, neck_crest], outline);
        painter.line_segment([neck_crest, poll], outline);
        painter.line_segment([poll, forehead], outline);
        painter.line_segment([forehead, nose_bridge], outline);
        painter.line_segment([nose_bridge, muzzle_tip], outline);
        painter.line_segment([muzzle_tip, chin], outline);
        painter.line_segment([chin, jaw], outline);
        painter.line_segment([jaw, throat_latch], outline);
        painter.line_segment([throat_latch, neck_base_front], outline);
        painter.line_segment([neck_base_front, chest], outline);
        painter.line_segment([chest, belly_front], outline);
        painter.line_segment([belly_front, belly_mid], outline);
        painter.line_segment([belly_mid, belly_rear], outline);
        painter.line_segment([belly_rear, rump], outline);

        // Tail.
        painter.line_segment([pt(-20.8, -18.1), pt(-28.6, -27.8)], outline);
        painter.line_segment([pt(-20.2, -16.9), pt(-28.0, -22.1)], (1.6, horse_accent));

        // Head and face details.
        painter.line_segment([pt(19.3, -31.0), pt(20.8, -34.4)], outline);
        painter.line_segment([pt(16.8, -31.0), pt(17.3, -34.1)], outline);
        painter.line_segment([pt(25.8, -25.4), pt(29.3, -24.1)], (1.2, horse_line));
        painter.circle_filled(pt(24.2, -25.8), 1.25, Color32::from_rgb(38, 30, 24));
        painter.circle_filled(pt(30.2, -22.6), 0.95, Color32::from_rgb(66, 46, 32));

        // All hoof points are exactly on the ground line (base.y).
        let legs = [
            (
                -15.5_f32, -14.0_f32, -17.2_f32, -5.8_f32, -16.6_f32, 0.0_f32,
            ),
            (-7.5, -13.6, -6.8, -5.2, -7.4, 0.0),
            (4.5, -16.3, 6.5, -6.5, 6.1, 0.0),
            (9.6, -17.2, 12.4, -6.0, 11.8, 0.0),
        ];
        for (sx, sy, kx, ky, hx, hy) in legs {
            let hip = pt(sx, sy);
            let knee = pt(kx, ky);
            let hoof = pt(hx, hy);
            painter.line_segment([hip, knee], leg_stroke);
            painter.line_segment([knee, hoof], leg_stroke);
            painter.circle_filled(knee, 1.6, horse_accent);
            painter.line_segment(
                [
                    Pos2::new(hoof.x - facing * 2.6, hoof.y),
                    Pos2::new(hoof.x + facing * 2.6, hoof.y),
                ],
                (2.3, horse_accent),
            );
        }

        // Rider line art.
        let rider_stroke = (2.0, Color32::from_gray(232));
        let saddle = pt(-2.2, -24.2);
        let rider_hips = Pos2::new(saddle.x - facing * 1.5, saddle.y + 3.0);
        let rider_torso = Pos2::new(rider_hips.x - facing * 0.5, rider_hips.y - 12.0);
        let rider_neck = Pos2::new(rider_torso.x, rider_torso.y - 8.0);
        let rider_head = Pos2::new(rider_neck.x, rider_neck.y - 8.0);
        painter.circle_filled(rider_head, 6.5, rider_color);
        painter.line_segment([rider_neck, rider_torso], rider_stroke);
        painter.line_segment([rider_torso, rider_hips], rider_stroke);
        painter.line_segment(
            [
                rider_hips,
                Pos2::new(rider_hips.x - facing * 6.0, rider_hips.y + 4.5),
            ],
            rider_stroke,
        );
        painter.line_segment(
            [
                rider_hips,
                Pos2::new(rider_hips.x + facing * 5.0, rider_hips.y + 4.2),
            ],
            rider_stroke,
        );
        let arm_start = Pos2::new(rider_torso.x + facing * 0.8, rider_torso.y + 2.0);
        let arm_end = Pos2::new(arm_start.x + facing * 12.0, arm_start.y + 1.5);
        painter.line_segment([arm_start, arm_end], rider_stroke);
        let weapon_anchor = arm_end;
        draw_weapon_icon(painter, weapon_anchor, facing, weapon_icon);
    }
}

fn weapon_icon_kind(group: WeaponGroup) -> WeaponIcon {
    match group {
        WeaponGroup::Unarmed => WeaponIcon::Unarmed,
        WeaponGroup::Axes => WeaponIcon::Axe,
        WeaponGroup::Basic => WeaponIcon::Basic,
        WeaponGroup::Blunt => WeaponIcon::Blunt,
        WeaponGroup::Bows => WeaponIcon::Bow,
        WeaponGroup::Crossbows => WeaponIcon::Crossbow,
        WeaponGroup::Double => WeaponIcon::Double,
        WeaponGroup::Ensnaring => WeaponIcon::Ensnaring,
        WeaponGroup::Lashes => WeaponIcon::Lash,
        WeaponGroup::LargeSwords => WeaponIcon::Sword,
        WeaponGroup::SmallSwords => WeaponIcon::Dagger,
        WeaponGroup::Polearms => WeaponIcon::Polearm,
        WeaponGroup::Spears => WeaponIcon::Spear,
        WeaponGroup::Shields => WeaponIcon::Shield,
    }
}

fn draw_weapon_icon(painter: &egui::Painter, pos: Pos2, facing: f32, icon: WeaponIcon) {
    let stroke = (2.0, Color32::from_gray(220));
    let accent = Color32::from_gray(170);
    match icon {
        WeaponIcon::Sword => {
            let tip = Pos2::new(pos.x + facing * 12.0, pos.y - 10.0);
            let guard = Pos2::new(pos.x + facing * 3.0, pos.y - 2.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment(
                [
                    Pos2::new(guard.x - facing * 3.0, guard.y + 2.0),
                    Pos2::new(guard.x + facing * 3.0, guard.y - 2.0),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(pos.x - facing * 1.0, pos.y + 1.0), 1.5, accent);
        }
        WeaponIcon::Dagger => {
            let tip = Pos2::new(pos.x + facing * 8.0, pos.y - 6.0);
            let guard = Pos2::new(pos.x + facing * 2.0, pos.y - 1.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment(
                [
                    Pos2::new(guard.x - facing * 2.0, guard.y + 1.5),
                    Pos2::new(guard.x + facing * 2.0, guard.y - 1.5),
                ],
                stroke,
            );
        }
        WeaponIcon::Axe => {
            let handle_end = Pos2::new(pos.x + facing * 8.0, pos.y - 6.0);
            painter.line_segment([pos, handle_end], stroke);
            let blade_top = Pos2::new(handle_end.x + facing * 3.0, handle_end.y - 3.0);
            let blade_bottom = Pos2::new(handle_end.x + facing * 3.0, handle_end.y + 3.0);
            painter.line_segment([handle_end, blade_top], stroke);
            painter.line_segment([handle_end, blade_bottom], stroke);
        }
        WeaponIcon::Spear => {
            let tip = Pos2::new(pos.x + facing * 16.0, pos.y - 10.0);
            let base = Pos2::new(pos.x + facing * 11.0, pos.y - 7.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment([tip, Pos2::new(base.x, base.y + 3.0)], stroke);
            painter.line_segment([tip, Pos2::new(base.x, base.y - 3.0)], stroke);
        }
        WeaponIcon::Polearm => {
            let tip = Pos2::new(pos.x + facing * 18.0, pos.y - 12.0);
            let blade_back = Pos2::new(tip.x - facing * 4.0, tip.y + 2.0);
            let blade_low = Pos2::new(tip.x - facing * 2.0, tip.y + 7.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment([tip, blade_back], stroke);
            painter.line_segment([blade_back, blade_low], stroke);
            painter.line_segment([blade_low, tip], stroke);
            painter.line_segment(
                [
                    blade_back,
                    Pos2::new(blade_back.x - facing * 3.0, blade_back.y - 2.0),
                ],
                stroke,
            );
        }
        WeaponIcon::Bow => {
            let grip = Pos2::new(pos.x + facing * 2.0, pos.y - 4.0);
            let top = Pos2::new(grip.x, grip.y - 8.0);
            let mid = Pos2::new(grip.x + facing * 4.0, grip.y);
            let bottom = Pos2::new(grip.x, grip.y + 8.0);
            painter.line_segment([pos, grip], stroke);
            painter.line_segment([top, mid], stroke);
            painter.line_segment([mid, bottom], stroke);
            painter.line_segment([top, bottom], (1.0, accent));
        }
        WeaponIcon::Crossbow => {
            let stock_end = Pos2::new(pos.x + facing * 10.0, pos.y - 2.0);
            let limb_center = Pos2::new(pos.x + facing * 6.0, pos.y - 4.0);
            painter.line_segment([pos, stock_end], stroke);
            painter.line_segment(
                [
                    Pos2::new(limb_center.x, limb_center.y - 4.0),
                    Pos2::new(limb_center.x, limb_center.y + 4.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(limb_center.x - facing * 3.0, limb_center.y - 4.0),
                    Pos2::new(limb_center.x - facing * 3.0, limb_center.y + 4.0),
                ],
                (1.0, accent),
            );
            painter.line_segment(
                [
                    Pos2::new(pos.x + facing * 5.0, pos.y - 4.0),
                    Pos2::new(pos.x + facing * 9.0, pos.y - 4.0),
                ],
                (1.0, accent),
            );
        }
        WeaponIcon::Blunt => {
            let end = Pos2::new(pos.x + facing * 8.0, pos.y - 6.0);
            painter.line_segment([pos, end], stroke);
            let head = Rect::from_center_size(end, egui::vec2(5.0, 5.0));
            painter.rect_filled(head, 1.0, accent);
        }
        WeaponIcon::Lash => {
            let p1 = Pos2::new(pos.x + facing * 4.0, pos.y - 6.0);
            let p2 = Pos2::new(pos.x + facing * 8.0, pos.y - 2.0);
            let p3 = Pos2::new(pos.x + facing * 12.0, pos.y - 8.0);
            painter.line_segment([pos, p1], stroke);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.circle_filled(p3, 2.0, accent);
        }
        WeaponIcon::Basic => {
            let end = Pos2::new(pos.x + facing * 9.0, pos.y - 7.0);
            painter.line_segment([pos, end], stroke);
            painter.circle_filled(Pos2::new(end.x - facing * 1.0, end.y), 1.5, accent);
        }
        WeaponIcon::Double => {
            let end = Pos2::new(pos.x + facing * 14.0, pos.y - 10.0);
            painter.line_segment([pos, end], stroke);
            painter.line_segment([pos, Pos2::new(pos.x + facing * 2.5, pos.y - 4.0)], stroke);
            painter.line_segment([end, Pos2::new(end.x - facing * 2.5, end.y + 4.0)], stroke);
        }
        WeaponIcon::Ensnaring => {
            let end = Pos2::new(pos.x + facing * 10.0, pos.y - 6.0);
            painter.line_segment([pos, end], stroke);
            let ring = Rect::from_center_size(end, egui::vec2(6.0, 6.0));
            painter.rect_stroke(ring, 3.0, (1.0, accent));
            painter.line_segment(
                [
                    Pos2::new(ring.left(), ring.center().y),
                    Pos2::new(ring.right(), ring.center().y),
                ],
                (1.0, accent),
            );
        }
        WeaponIcon::Shield => {
            let rect = Rect::from_center_size(
                Pos2::new(pos.x + facing * 6.0, pos.y - 6.0),
                egui::vec2(8.0, 12.0),
            );
            painter.rect_filled(rect, 2.0, Color32::from_gray(180));
            painter.line_segment(
                [
                    Pos2::new(rect.center().x, rect.top() + 2.0),
                    Pos2::new(rect.center().x, rect.bottom() - 2.0),
                ],
                (1.0, Color32::from_gray(120)),
            );
        }
        WeaponIcon::Unarmed | WeaponIcon::Other => {
            painter.circle_filled(pos, 2.5, Color32::from_gray(200));
        }
    }
}

impl eframe::App for SimGuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.show(ctx);
        #[cfg(target_arch = "wasm32")]
        self.update_cloud(ctx);
    }
}

impl SimGuiApp {
    fn show(&mut self, ctx: &egui::Context) {
        let player_editors_were_open = self.show_player_editor;
        let dt = ctx.input(|i| i.unstable_dt).min(0.05) * self.time_scale;
        let screen_rect = ctx.input(|i| i.screen_rect);
        if screen_rect.size() != self.last_screen_size {
            self.last_screen_size = screen_rect.size();
            ctx.request_repaint();
        }
        self.refresh_stop_distance();
        self.poll_job();
        if self.background_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.update_sim(dt);

        if let Some(job) = &self.background_job {
            let progress = (job.control.completed() as f32
                / job.control.total().max(1) as f32)
                .clamp(0.0, 1.0);
            // Float over the viewport so starting a job never changes panel sizes.
            egui::Area::new(egui::Id::new("calculation_progress_overlay"))
                .fixed_pos(egui::pos2(screen_rect.left(), screen_rect.bottom() - 3.0))
                .movable(false)
                .constrain(false)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(screen_rect.width(), 3.0),
                        egui::Sense::click(),
                    );
                    ui.painter().rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
                    let filled = Rect::from_min_size(
                        rect.min,
                        egui::vec2(rect.width() * progress, rect.height()),
                    );
                    ui.painter()
                        .rect_filled(filled, 0.0, ui.visuals().selection.bg_fill);
                    if response
                        .on_hover_text(format!(
                            "{}: {:.0}% — Click to cancel",
                            job.label,
                            progress * 100.0
                        ))
                        .clicked()
                    {
                        job.control.cancel();
                    }
                });
        }

        egui::TopBottomPanel::top("controls").show(ctx, |ui| {
            if let Some(message) = &self.job_message {
                ui.label(message);
            }
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.active_tab,
                    MainTab::Simulator,
                    MainTab::Simulator.label(),
                );
                ui.selectable_value(
                    &mut self.active_tab,
                    MainTab::DetailedStats,
                    MainTab::DetailedStats.label(),
                );
                ui.selectable_value(&mut self.active_tab, MainTab::Tools, MainTab::Tools.label());
                #[cfg(not(target_arch = "wasm32"))]
                ui.selectable_value(&mut self.active_tab, MainTab::FeatureRequests, MainTab::FeatureRequests.label());
                if self.active_tab == MainTab::Simulator {
                    ui.separator();
                    if ui
                        .button(if self.running { "Pause" } else { "Start" })
                        .clicked()
                    {
                        if !self.running {
                            self.prepare_to_advance();
                        }
                        self.running = !self.running;
                    }
                    if ui.button("Reset").clicked() {
                        self.running = false;
                        self.reset_positions();
                    }
                    if !self.running {
                        if ui.button("Next second").clicked() {
                            self.prepare_to_advance();
                            self.sim.tick();
                        }
                    }
                    ui.separator();
                    ui.label("Start distance (ft)");
                    let mut start_distance = self.sim.config.start_distance;
                    if ui
                        .add(
                            egui::Slider::new(&mut start_distance, 0.0..=MAX_START_DISTANCE_FT)
                                .step_by(5.0),
                        )
                        .changed()
                    {
                        self.sim.config.set_start_distance(start_distance);
                        if !self.running {
                            self.reset_positions();
                        }
                    }
                    ui.label("Timescale");
                    ui.add(egui::Slider::new(&mut self.time_scale, 0.25..=4.0).step_by(0.25));
                }
            });
        });

        #[cfg(target_arch = "wasm32")]
        jobs::show_feature_requests(self.active_tab == MainTab::FeatureRequests, ctx.available_rect().top());

        if self.active_tab == MainTab::FeatureRequests {
            egui::CentralPanel::default().show(ctx, |ui| {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    ui.heading("Feature requests");
                    ui.label("Suggest an improvement and follow its pull request and preview on the website.");
                    ui.hyperlink_to("Open feature requests", "https://feature.sim-gui.com/");
                }
                #[cfg(target_arch = "wasm32")]
                let _ = ui;
            });
            return;
        }

        if self.active_tab == MainTab::Tools {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_tools_tab(
                    ui,
                    &mut self.active_tool_tab,
                    &mut self.wound_tool_damage,
                    &mut self.wound_tool_days_until_point_healed,
                    &mut self.wound_tool_days,
                    &mut self.wound_tool_tended,
                    &mut self.wound_tool_fast_healer,
                    &mut self.essence_tool_maximum,
                    &mut self.essence_tool_starting,
                    &mut self.essence_tool_change,
                    &mut self.ego_tool,
                    &self.fighter_presets,
                );
            });
            return;
        }

        if self.active_tab == MainTab::DetailedStats {
            let mut run_bulk = false;
            egui::CentralPanel::default().show(ctx, |ui| {
                render_detailed_stats_tab(
                    ui,
                    &self.players,
                    self.sim.config.start_distance,
                    &mut self.bulk_runs,
                    &mut self.bulk_seed,
                    self.bulk_last_seed,
                    &self.bulk_result,
                    self.bulk_sim_duration,
                    &mut run_bulk,
                );
            });
            if run_bulk {
                self.running = false;
                self.run_bulk_sim();
            }
            return;
        }

        egui::SidePanel::left("players")
            .resizable(true)
            .min_width(220.0)
            .show(ctx, |ui| {
                ui.heading("Characters");
                ui.separator();
                for idx in 0..self.players.len() {
                    let weapon_name = self
                        .weapon_catalog
                        .get(self.players[idx].weapon_id)
                        .map(|weapon| weapon.name.as_str())
                        .unwrap_or("Unarmed");
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Customize").clicked() {
                                self.show_player_editor[idx] = true;
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                truncated_label(ui, format!("{} ({})", self.players[idx].name, weapon_name));
                            });
                        });
                    });
                    ui.label(format!("Move: {:.0} ft/s", self.players[idx].move_speed));
                    if idx == 0 {
                        ui.separator();
                    }
                }
                ui.separator();
                ui.heading("Bulk sim");
                ui.horizontal(|ui| {
                    truncated_label(ui, "Runs");
                    ui.add(
                        egui::DragValue::new(&mut self.bulk_runs)
                            .clamp_range(1..=u32::MAX)
                            .speed(100.0),
                    );
                });
                if ui.add_enabled(self.background_job.is_none(), egui::Button::new("Run bulk")).clicked() {
                    self.running = false;
                    self.run_bulk_sim();
                }
                if let Some(job) = &self.background_job {
                    ui.label(format!("{}: {} / {}", job.label, job.control.completed(), job.control.total()));
                    if ui.button("Cancel calculation").clicked() { job.control.cancel(); }
                }
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(result) = &self.bulk_result {
                            let total_runs = (result.wins.iter().copied().sum::<u32>()
                                + result.ties)
                                .max(1) as f32;
                            for (idx, player) in self.players.iter().enumerate() {
                                let wins = result.wins.get(idx).copied().unwrap_or(0);
                                truncated_label_with_suffix(
                                    ui,
                                    &player.name,
                                    format!("wins: {wins} ({:.1}%)", wins as f32 * 100.0 / total_runs),
                                );
                            }
                            if result.ties > 0 {
                                truncated_label_with_suffix(
                                    ui,
                                    "Ties/timeouts:",
                                    format!("{} ({:.1}%)", result.ties, result.ties as f32 * 100.0 / total_runs),
                                );
                            }
                            truncated_label(ui, format!("Avg duration: {:.1}s", result.avg_duration));
                            egui::CollapsingHeader::new("Detailed metrics")
                                .default_open(true)
                                .show(ui, |ui| {
                                    truncated_label(ui, format!(
                                        "Shortest fight: {}s",
                                        result.shortest_duration
                                    ));
                                    truncated_label(ui, format!(
                                        "Longest fight: {}s",
                                        result.longest_duration
                                    ));
                                    truncated_label(ui, format!(
                                        "Highest crit HP hit: {}",
                                        result.highest_single_crit_hit
                                    ));
                                    truncated_label(ui, format!(
                                        "Highest non-crit HP hit: {}",
                                        result.highest_single_noncrit_hit
                                    ));
                                    truncated_label(ui, format!(
                                        "Highest shield hit: {}",
                                        result.highest_single_shield_hit
                                    ));
                                    if result.shields_present {
                                        truncated_label(ui, format!(
                                            "Shield breaks: {}",
                                            result.shield_breaks
                                        ));
                                        if result.shield_breaks > 0 {
                                            truncated_label(ui, format!(
                                                "Avg hits shield survived: {:.2}",
                                                result.avg_hits_shield_survived
                                            ));
                                        } else {
                                            truncated_label(ui, "Avg hits shield survived: n/a (no breaks)");
                                        }
                                    }
                                    truncated_label(ui, format!("Instakills: {}", result.instakills));
                                    truncated_label(ui, format!(
                                        "Max one-side knockback in a fight: {:.1} ft",
                                        result.max_total_knockback_one_side_ft
                                    ));
                                    ui.separator();
                                    truncated_label(ui, format!(
                                        "Fights w/ 2+ charges: {}",
                                        result.fights_with_second_charge
                                    ));
                                    truncated_label(ui, format!(
                                        "Fights w/ trauma: {}",
                                        result.fights_with_trauma
                                    ));
                                    truncated_label(ui, format!(
                                        "Fights w/ trauma on first exchange: {}",
                                        result.fights_with_trauma_first_exchange
                                    ));
                                    truncated_label(ui, format!(
                                        "Fights w/ 20ft knockback: {}",
                                        result.fights_with_knockback_20ft
                                    ));
                                    for idx in 0..self.players.len() {
                                        let name = &self.players[idx].name;
                                        let avg_dealt = result
                                            .avg_damage_dealt_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0.0);
                                        let avg_taken = result
                                            .avg_damage_taken_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0.0);
                                        let avg_rolled = result
                                            .avg_damage_rolled_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0.0);
                                        let avg_landed = result
                                            .avg_damage_landed_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0.0);
                                        let avg_hp = result
                                            .avg_remaining_hp_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0.0);
                                        let top_crit_hit = result
                                            .highest_single_crit_hit_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0);
                                        let top_noncrit_hit = result
                                            .highest_single_noncrit_hit_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0);
                                        let top_shield_hit = result
                                            .highest_single_shield_hit_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0);
                                        let instakills = result
                                            .instakills_by_team
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(0);
                                        ui.separator();
                                        truncated_label(ui, format!("{name} avg dmg dealt: {:.1}", avg_dealt));
                                        truncated_label(ui, format!("{name} avg dmg taken: {:.1}", avg_taken));
                                        truncated_label(ui, format!(
                                            "{name} average damage rolled: {:.1}",
                                            avg_rolled
                                        ));
                                        truncated_label(ui, format!(
                                            "{name} average damage landed: {:.1}",
                                            avg_landed
                                        ));
                                        truncated_label(ui, format!("{name} avg remaining HP: {:.1}", avg_hp));
                                        truncated_label(ui, format!(
                                            "{name} highest crit hit: {}",
                                            top_crit_hit
                                        ));
                                        truncated_label(ui, format!(
                                            "{name} highest non-crit hit: {}",
                                            top_noncrit_hit
                                        ));
                                        truncated_label(ui, format!(
                                            "{name} highest shield hit: {}",
                                            top_shield_hit
                                        ));
                                        truncated_label(ui, format!("{name} instakills: {}", instakills));
                                    }
                                });
                            if let Some(duration) = self.bulk_sim_duration {
                                truncated_label(ui, format!("Sim time: {:.2}s", duration.as_secs_f64()));
                            }
                        } else {
                            truncated_label(ui, "No bulk results yet.");
                            truncated_label(ui, "Click 'Run bulk' to generate metrics.");
                        }
                    });
            });

        egui::SidePanel::right("status")
            .resizable(false)
            .min_width(200.0)
            .show(ctx, |ui| {
                ui.heading("Status");
                ui.separator();
                ui.label(format!("Elapsed: {}s", self.sim.elapsed_seconds));
                ui.label(format!(
                    "Distance: {:.1} ft | Timescale: {:.2}x",
                    self.sim.distance(),
                    self.time_scale
                ));
                ui.label(format!(
                    "Stop distance: {:.1} ft",
                    self.sim.config.stop_distance
                ));
                ui.separator();
                ui.label(format!(
                    "{} HP: {}",
                    self.sim.combatants[0].sheet.name, self.sim.combatants[0].state.hp
                ));
                ui.label(format!(
                    "{} HP: {}",
                    self.sim.combatants[1].sheet.name, self.sim.combatants[1].state.hp
                ));
                if self.sim.done && self.sim.combatants.iter().any(|c| matches!(
                    c.state.assassination.bleed_out, sim::BleedOut::Bleeding { .. }
                )) && ui.button("Advance bleeding checks by 10 seconds").clicked() {
                    self.sim.advance_postcombat_bleeding();
                }
                let mut spell_action = None;
                for (index, combatant) in self.sim.combatants.iter().enumerate() {
                    if combatant.sheet.modifiers.apply_i32(0, sim::StatIdI32::FlagIdealSelf) > 0 {
                        let bonus = combatant.ideal_self_bonuses();
                        ui.label(format!("{} — Ideal Self: {}", combatant.sheet.name,
                            if combatant.state.hp >= combatant.sheet.vitals.max_hp { "active" } else { "injured" }));
                        ui.small(format!("Damage {:+}, Feat of Strength {:+}, DR {:+}",
                            bonus.damage, bonus.feat_of_strength, bonus.damage_reduction));
                    }
                    if combatant.weapon_setups.is_some() {
                        if let Some(pending) = &combatant.state.weapon_setup.pending {
                            ui.small(format!("{}: drawing {} setup (ready at {:.0}s)", combatant.sheet.name, pending.target.label(), pending.attack_ready_at));
                        } else {
                            ui.small(format!("{}: {} setup", combatant.sheet.name, combatant.state.weapon_setup.active.label()));
                        }
                        if combatant.state.weapon_setup.ranged_dropped {
                            ui.small("Ranged weapon dropped");
                        }
                    }
                    if let Some(woad) = combatant.state.active_effects.iter().find(|e| e.id == "racial_warrior_woad") {
                        ui.small(format!("{}: Warrior Woad — STR {}/{:02}, +6 Defense, {}s", combatant.sheet.name,
                            combatant.current_strength().base, combatant.current_strength().percentile, woad.remaining_seconds));
                    }
                    let injury = &combatant.state.assassination;
                    match injury.bleed_out {
                        sim::BleedOut::Bleeding { seconds_until_check } => {
                            ui.small(format!("{} is bleeding out (next check in {seconds_until_check}s)", combatant.sheet.name));
                        }
                        sim::BleedOut::Stable => { ui.small(format!("{} has stabilized", combatant.sheet.name)); }
                        sim::BleedOut::Dead => { ui.small(format!("{} died from bleeding", combatant.sheet.name)); }
                        sim::BleedOut::None if injury.unconscious_seconds > 0 => {
                            ui.small(format!("{} is unconscious for {}s", combatant.sheet.name, injury.unconscious_seconds));
                        }
                        sim::BleedOut::None if injury.silenced_seconds > 0 => {
                            ui.small(format!("{} is silenced for {}s", combatant.sheet.name, injury.silenced_seconds));
                        }
                        sim::BleedOut::None => {}
                    }
                    if combatant.state.arborite.unconscious_seconds > 0 {
                        ui.small(format!("{}: unconscious (Warrior Woad), {}s", combatant.sheet.name, combatant.state.arborite.unconscious_seconds));
                    }
                    if let Some((physical, mental)) = combatant.state.arborite.woad_expiry_saved {
                        ui.small(format!("{} Woad saves: Physical {}, Mental {}", combatant.sheet.name,
                            if physical { "saved" } else { "failed" }, if mental { "saved" } else { "failed" }));
                    }
                    if combatant.silent_defiance_holding_still() {
                        ui.small(format!("{}: Silent Defiance — holding still", combatant.sheet.name));
                    }
                    if combatant.magic.loadout.knows_echo_strike
                        || !combatant.magic.loadout.known_spells.is_empty()
                    {
                        ui.push_id(("magic_status", index), |ui| {
                            ui.separator();
                            ui.label(format!("{} — Magic", combatant.sheet.name));
                            if let Some((caster, error)) = &self.spell_error {
                                if *caster == index {
                                    ui.colored_label(egui::Color32::YELLOW, error);
                                }
                            }
                            let state = &combatant.state.magic;
                            if let Some(cast) = &state.casting {
                                ui.label(format!(
                                    "Casting {}: {}s",
                                    cast.definition.name,
                                    cast.completes_at.saturating_sub(self.sim.elapsed_seconds)
                                ));
                                if !self.running {
                                    ui.small("Paused — press Start or Next second to advance casting.");
                                }
                                if ui.button("Cancel cast").clicked() {
                                    spell_action = Some((index, game_logic::SpellAction::Cancel));
                                }
                            } else {
                                for spell in hackmaster_sim::core::magic::spell_catalog() {
                                    if combatant.magic.loadout.knows_spell(&spell.id)
                                        && ui.add_enabled(!self.sim.done, egui::Button::new(format!("Cast {}", spell.name))).clicked() {
                                        spell_action = Some((index, game_logic::SpellAction::Cast(spell.id.clone())));
                                    }
                                }
                            }
                            if let Some(channel) = &state.channeling {
                                ui.label(format!("Channelling {}", channel.definition.name));
                                if ui.button("Stop channelling").clicked() {
                                    spell_action = Some((index, game_logic::SpellAction::StopChanneling));
                                }
                            }
                            if let Some((_, end)) = state.fatigue {
                                ui.small(format!(
                                    "Spell fatigue: {}s",
                                    end.saturating_sub(self.sim.elapsed_seconds)
                                ));
                            }
                            for spell in hackmaster_sim::core::magic::spell_catalog() {
                                if let Some(effect) = combatant.state.active_effects.iter().find(|effect| effect.id == spell.id && effect.remaining_seconds > 0) {
                                    ui.small(format!("{} active: {}s", spell.name, effect.remaining_seconds));
                                }
                            }
                            for line in game_logic::echo_status_lines(state, self.sim.elapsed_seconds) {
                                ui.small(line);
                            }
                            if (state.armed_echo.is_some() || !state.echoes.is_empty())
                                && ui.button(&hackmaster_sim::core::magic::SpellKind::EchoStrike
                                    .catalog_entry().echo_status.as_ref().expect("validated echo status").dismiss).clicked()
                            {
                                spell_action = Some((index, game_logic::SpellAction::DismissEcho));
                            }
                        });
                    }
                    if combatant.tactical_policy.enabled {
                        let styles = if combatant.active_style_ids.is_empty() {
                            "No style".to_string()
                        } else {
                            combatant.active_style_ids.join(" + ")
                        };
                        ui.label(format!("{} style: {styles}", combatant.sheet.name));
                        if let Some(directive) = combatant.last_tactical_directive.as_ref() {
                            ui.small(format!("Last: {directive}"));
                        }
                    }
                }
                if let Some((caster, action)) = spell_action {
                    self.handle_spell_action(caster, action);
                    ctx.request_repaint();
                }
                if let Some(event) = &self.sim.last_event {
                    ui.separator();
                    ui.label(sim::format_combat_event_line(event, &self.sim.combatants));
                }
                ui.label(if self.sim.done {
                    "State: Done"
                } else if self.running {
                    "State: Running"
                } else {
                    "State: Idle"
                });
                ui.separator();
                ui.label(format!(
                    "{}: {}",
                    self.players[0].name,
                    self.weapon_catalog
                        .get(self.players[0].weapon_id)
                        .map(|weapon| weapon.name.as_str())
                        .unwrap_or("Unarmed")
                ));
                ui.label(format!(
                    "{}: {}",
                    self.players[1].name,
                    self.weapon_catalog
                        .get(self.players[1].weapon_id)
                        .map(|weapon| weapon.name.as_str())
                        .unwrap_or("Unarmed")
                ));
                ui.separator();
                ui.label("Combat log");
                self.combat_log.show(ui, &self.sim);
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let rect = ui.max_rect();
            let response = ui.allocate_rect(rect, egui::Sense::hover());
            self.draw_arena(ui, response.rect);
        });

        for idx in 0..self.players.len() {
            if sync_tactical_draft_on_open(
                player_editors_were_open[idx],
                self.show_player_editor[idx],
                &self.players[idx].tactical_policy,
                &mut self.tactical_drafts[idx],
            ) {
                self.tactical_pending_loads[idx] = None;
                self.tactical_confirm_overwrites[idx] = false;
                self.tactical_confirm_deletes[idx] = false;
            }
            let name = self.players[idx].name.clone();
            let player_names = [self.players[0].name.clone(), self.players[1].name.clone()];
            let mut open = self.show_player_editor[idx];
            let title = format!("Customize {name}");
            let mut run_dps_test = false;
            let mut plot_request = None;
            let mut tactics_applied = false;
            egui::Window::new(title)
                .id(egui::Id::new(format!("player_editor_{idx}")))
                .open(&mut open)
                .default_size(match self.player_editor_tabs[idx] {
                    PlayerEditorTab::Core => egui::vec2(600.0, 550.0),
                    PlayerEditorTab::Tools if self.fighter_tools[idx] == FighterTool::Macros => egui::vec2(960.0, 900.0),
                    _ => egui::vec2(560.0, 740.0),
                })
                .resizable(true)
                .show(ctx, |ui| {
                    let id_prefix = if idx == 0 { "p1" } else { "p2" };
                    let damage_plot_iterations = &mut self.damage_plot_iterations[idx];
                    let damage_roll_plot = &mut self.damage_roll_plots[idx];
                    let tactical_draft = &mut self.tactical_drafts[idx];
                    let tactical_preset_index = &mut self.tactical_preset_indices[idx];
                    let tactical_preset_name = &mut self.tactical_preset_names[idx];
                    let tactical_message = &mut self.tactical_messages[idx];
                    let tactical_pending_load = &mut self.tactical_pending_loads[idx];
                    let tactical_confirm_overwrite = &mut self.tactical_confirm_overwrites[idx];
                    let tactical_confirm_delete = &mut self.tactical_confirm_deletes[idx];
                    let (player, opponent) = if idx == 0 {
                        let (left, right) = self.players.split_at_mut(1);
                        (&mut left[0], &right[0])
                    } else {
                        let (left, right) = self.players.split_at_mut(1);
                        (&mut right[0], &left[0])
                    };
                    render_player_editor(
                        ui,
                        id_prefix,
                        player,
                        &mut self.player_colors[idx],
                        opponent,
                        &self.weapon_catalog,
                        &self.armor_catalog,
                        &self.shield_catalog,
                        &self.race_catalog,
                        &self.talent_catalog,
                        &self.npc_presets,
                        &mut self.fighter_presets,
                        &mut self.job_message,
                        &mut self.player_editor_tabs[idx],
                        &mut self.fighter_tools[idx],
                        &mut self.talent_filters[idx],
                        damage_plot_iterations,
                        damage_roll_plot,
                        &mut plot_request,
                        &mut self.derived_cache[idx],
                        &mut self.macro_panels[idx],
                        &player_names,
                        &mut self.dps_attacker_idx,
                        &mut self.dps_defender_idx,
                        &mut self.dps_iterations,
                        &mut self.dps_duration_seconds,
                        &mut self.dps_seed,
                        &self.dps_result,
                        self.dps_sim_duration,
                        &mut run_dps_test,
                        tactical_draft,
                        &mut self.tactical_presets,
                        tactical_preset_index,
                        tactical_preset_name,
                        tactical_message,
                        tactical_pending_load,
                        tactical_confirm_overwrite,
                        tactical_confirm_delete,
                        self.sim.elapsed_seconds > 0,
                        &mut tactics_applied,
                    );
                });
            self.show_player_editor[idx] = open;
            if let Some(iterations) = plot_request {
                self.start_job(JobKind::Plot {
                    player_idx: idx,
                    iterations,
                });
            }
            if run_dps_test {
                self.running = false;
                self.run_dps_test();
            }
            if tactics_applied {
                self.running = false;
                self.reset_positions();
            }
        }

        if self.running || self.background_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(if self.running {
                0
            } else {
                50
            }));
        }
    }
}

fn truncated_label(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    let (response, elided) = truncated_label_response(ui, &text);
    if elided {
        response // egui already shows the full text when the label is elided.
    } else {
        response.on_hover_text(text)
    }
}

fn truncated_label_response(ui: &mut egui::Ui, text: &str) -> (egui::Response, bool) {
    let mut job = egui::WidgetText::from(text).into_layout_job(
        ui.style(),
        egui::FontSelection::Default,
        ui.layout().vertical_align(),
    );
    job.wrap.max_width = ui.available_width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.halign = ui.layout().horizontal_placement();
    job.justify = ui.layout().horizontal_justify();
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let elided = galley.elided;
    (ui.add(egui::Label::new(galley)), elided)
}

fn truncated_label_with_suffix(ui: &mut egui::Ui, label: &str, suffix: String) -> egui::Response {
    let full_text = format!("{label} {suffix}");
    let mut hovering_elided_label = false;
    let response = ui.horizontal(|ui| {
        // Reserve the result's width before giving the name the remaining space.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(suffix).wrap(false));
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let (response, elided) = truncated_label_response(ui, label);
                hovering_elided_label = response.hovered() && elided;
            });
        });
    })
    .response;
    if hovering_elided_label {
        response
    } else {
        response.on_hover_text(full_text)
    }
}

fn render_player_editor_tabs(ui: &mut egui::Ui, id_prefix: &str, active_tab: &mut PlayerEditorTab) {
    ui.push_id(format!("{id_prefix}_tabs"), |ui| {
        ui.horizontal_wrapped(|ui| {
            for tab in PLAYER_EDITOR_TABS {
                ui.selectable_value(active_tab, tab, tab.label());
            }
        });
    });
    ui.separator();
}

fn sync_tactical_draft_on_open(
    was_open: bool,
    is_open: bool,
    active: &TacticalPolicy,
    draft: &mut TacticalPolicy,
) -> bool {
    if is_open && !was_open {
        *draft = active.clone();
        true
    } else {
        false
    }
}

fn apply_tactical_enabled_toggle(
    active: &mut TacticalPolicy,
    draft: &TacticalPolicy,
) -> Result<(), Vec<String>> {
    if draft.enabled {
        validate_policy(draft)?;
        *active = draft.clone();
    } else {
        active.enabled = false;
    }
    Ok(())
}

fn apply_tactical_ui_policy(
    active: &mut TacticalPolicy,
    draft: &TacticalPolicy,
) -> Result<bool, Vec<String>> {
    if active == draft {
        return Ok(false);
    }
    validate_policy(draft)?;
    *active = draft.clone();
    Ok(true)
}

fn render_tools_tab(
    ui: &mut egui::Ui,
    active_tool_tab: &mut ToolTab,
    wound_damage: &mut u32,
    days_until_point_healed: &mut f32,
    days: &mut u32,
    tended: &mut bool,
    fast_healer: &mut bool,
    maximum_essence: &mut u32,
    starting_essence: &mut u32,
    essence_change: &mut i64,
    ego: &mut game_logic::EgoGenerationInput,
    fighter_presets: &FighterPresetCatalog,
) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            active_tool_tab,
            ToolTab::WoundHealing,
            ToolTab::WoundHealing.label(),
        );
        ui.selectable_value(
            active_tool_tab,
            ToolTab::EssenceWounds,
            ToolTab::EssenceWounds.label(),
        );
        ui.selectable_value(active_tool_tab, ToolTab::EgoGeneration, ToolTab::EgoGeneration.label());
    });
    ui.separator();
    match *active_tool_tab {
        ToolTab::WoundHealing => {
            render_wound_calculator(
                ui,
                wound_damage,
                days_until_point_healed,
                days,
                tended,
                fast_healer,
            );
        }
        ToolTab::EssenceWounds => {
            render_essence_wound_calculator(ui, maximum_essence, starting_essence, essence_change);
        }
        ToolTab::EgoGeneration => render_ego_calculator(
            ui,
            ego,
            fighter_presets
                .entries()
                .iter()
                .find(|preset| preset.name.eq_ignore_ascii_case("Arthur Du Randt")),
        ),
    }
}

type CachedEgoPlan = std::sync::Arc<Result<game_logic::EgoGenerationPlan, &'static str>>;

fn cached_ego_plan(ui: &egui::Ui, input: game_logic::EgoGenerationInput) -> CachedEgoPlan {
    let id = ui.make_persistent_id("ego_generation_plan");
    if let Some((previous, plan)) = ui.data(|data| data.get_temp::<(game_logic::EgoGenerationInput, CachedEgoPlan)>(id)) {
        if previous == input { return plan; }
    }
    let plan = std::sync::Arc::new(game_logic::calculate_ego_generation(input));
    ui.data_mut(|data| data.insert_temp(id, (input, plan.clone())));
    plan
}

fn render_ego_calculator(
    ui: &mut egui::Ui,
    input: &mut game_logic::EgoGenerationInput,
    arthur: Option<&FighterPreset>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Maximum Ego");
        ui.add(
            egui::DragValue::new(&mut input.maximum)
                .clamp_range(0.0..=u32::MAX as f64)
                .speed(5.0),
        );
        input.current = input.current.min(input.maximum);
        ui.label("Current Ego");
        ui.add(
            egui::DragValue::new(&mut input.current)
                .clamp_range(0.0..=input.maximum)
                .speed(5.0),
        );
        ui.label("Days");
        ui.add(
            egui::DragValue::new(&mut input.days)
                .clamp_range(0..=game_logic::MAX_EGO_GENERATION_DAYS),
        );
        ui.label("Wis");
        ui.add(egui::DragValue::new(&mut input.wisdom).clamp_range(0..=u32::MAX));
        ui.label("Cha");
        ui.add(egui::DragValue::new(&mut input.charisma).clamp_range(0..=u32::MAX));
        if ui
            .add_enabled(arthur.is_some(), egui::Button::new("Arthur's Wis / Cha"))
            .on_hover_text("Load Arthur's Wisdom and Charisma from his saved fighter preset.")
            .clicked()
        {
            if let Some(preset) = arthur {
                input.use_fighter_preset(preset);
            }
        }
    });
    ui.small(format!(
        "Wisdom restores {}% of missing Ego. Charisma adds {}% of current Ego.",
        u64::from(input.wisdom) * 2,
        u64::from(input.charisma) * 2,
    ));
    ui.small("Each day's gain is rounded to the nearest 5 (halfway rounds up), then capped at Maximum Ego. Days count morning generations; no spending is included.");
    let cached_plan = cached_ego_plan(ui, *input);
    let plan = match cached_plan.as_ref() {
        Ok(plan) => plan,
        Err(message) => {
            ui.colored_label(Color32::RED, *message);
            return;
        }
    };
    ui.separator();
    ui.strong(format!(
        "Final Ego: {:.2} / {:.2}     Total gained: {:.2}",
        plan.final_ego, input.maximum, plan.total_gain
    ));
    let choice_label = |choice| match choice {
        game_logic::EgoChoice::Wisdom => "Wisdom",
        game_logic::EgoChoice::Charisma => "Charisma",
        game_logic::EgoChoice::Either => "Either (tie)",
    };
    if let Some(first) = plan.days.first() {
        ui.label(format!(
            "Next morning: {} (+{:.2} Ego)",
            choice_label(first.choice),
            first.ending - first.starting
        ));
    } else {
        ui.label("Zero days: no generation.");
    }
    let column_widths = [40.0, 100.0, 100.0, 100.0, 115.0, 100.0];
    ui.horizontal(|ui| {
        for (label, width) in [
            "Day",
            "Starting Ego",
            "Wis gain",
            "Cha gain",
            "Best choice",
            "Ending Ego",
        ]
        .into_iter()
        .zip(column_widths)
        {
            ui.add_sized(
                [width, 20.0],
                egui::Label::new(egui::RichText::new(label).strong()),
            );
        }
    });
    egui::ScrollArea::vertical()
        .id_source("ego_daily_plan")
        .show_rows(ui, 22.0, plan.days.len(), |ui, range| {
            for day in &plan.days[range] {
                ui.horizontal(|ui| {
                    let cells = [
                        day.day.to_string(),
                        format!("{:.2}", day.starting),
                        format!("+{:.2}", day.wisdom_gain),
                        format!("+{:.2}", day.charisma_gain),
                        choice_label(day.choice).to_string(),
                        format!("{:.2}", day.ending),
                    ];
                    for (index, (text, width)) in cells.into_iter().zip(column_widths).enumerate() {
                        let text = if index == 4 {
                            egui::RichText::new(text).strong()
                        } else {
                            egui::RichText::new(text)
                        };
                        ui.add_sized([width, 22.0], egui::Label::new(text));
                    }
                });
            }
        });
}

fn render_detailed_stats_tab(
    ui: &mut egui::Ui,
    players: &[PlayerConfig; 2],
    start_distance: f32,
    bulk_runs: &mut u32,
    bulk_seed: &mut u64,
    bulk_last_seed: Option<u64>,
    bulk_result: &Option<BulkSimResult>,
    bulk_sim_duration: Option<std::time::Duration>,
    run_bulk: &mut bool,
) {
    ui.heading("Detailed simulation statistics");
    ui.horizontal(|ui| {
        ui.label("Runs");
        ui.add(
            egui::DragValue::new(bulk_runs)
                .clamp_range(1..=u32::MAX)
                .speed(100.0),
        );
        ui.label("Seed");
        ui.add(egui::DragValue::new(bulk_seed).clamp_range(1..=u64::MAX));
        if ui.button("Run detailed simulation").clicked() {
            *run_bulk = true;
        }
        ui.separator();
        ui.label(format!("Start distance: {start_distance:.0} ft"));
    });
    ui.small(
        "The seed advances after each run. Enter an earlier seed to reproduce that exact batch.",
    );
    ui.separator();

    let Some(result) = bulk_result else {
        ui.label("No detailed result yet.");
        ui.label("Run the simulation to generate outcome, accuracy, damage, durability, trauma, and shield statistics.");
        return;
    };

    egui::ScrollArea::vertical().show(ui, |ui| {
        let total_runs = result.wins.iter().copied().sum::<u32>() + result.ties;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{total_runs} fights"));
            if let Some(seed) = bulk_last_seed {
                ui.label(format!("Seed {seed}"));
            }
            if let Some(duration) = bulk_sim_duration {
                ui.label(format!("Computed in {:.2}s", duration.as_secs_f64()));
            }
            if result.ties > 0 {
                ui.label(format!(
                    "Ties/timeouts: {} ({:.1}%)",
                    result.ties,
                    percent(u64::from(result.ties), u64::from(total_runs))
                ));
            }
        });
        ui.label(format!(
            "Fight duration — average {:.1}s | p10 {}s | median {}s | p90 {}s | p99 {}s",
            result.avg_duration,
            result.detailed.duration_p10,
            result.detailed.duration_p50,
            result.detailed.duration_p90,
            result.detailed.duration_p99,
        ));
        ui.small("Percentiles are more stable comparison points than shortest/longest-fight extremes.");
        ui.separator();

        ui.columns(2, |columns| {
            for idx in 0..2 {
                let ui = &mut columns[idx];
                ui.heading(players[idx].name.as_str());
                if let Some(stats) = result.detailed.teams.get(idx) {
                    render_detailed_team_stats(ui, stats, total_runs);
                } else {
                    ui.label("No team statistics available.");
                }
            }
        });

        ui.separator();
        egui::CollapsingHeader::new("Rare-event and movement diagnostics")
            .default_open(false)
            .show(ui, |ui| {
                ui.label(format!(
                    "Fights with trauma on first exchange: {} ({:.1}%)",
                    result.fights_with_trauma_first_exchange,
                    percent(
                        u64::from(result.fights_with_trauma_first_exchange),
                        u64::from(total_runs),
                    )
                ));
                ui.label(format!(
                    "Fights with 2+ charges: {} ({:.1}%)",
                    result.fights_with_second_charge,
                    percent(
                        u64::from(result.fights_with_second_charge),
                        u64::from(total_runs),
                    )
                ));
                ui.label(format!(
                    "Fights with a charge begun inside 20 ft: {} ({:.1}%)",
                    result.fights_with_charge_within_20ft,
                    percent(
                        u64::from(result.fights_with_charge_within_20ft),
                        u64::from(total_runs),
                    )
                ));
                ui.label(format!(
                    "Fights with 20+ ft knockback: {} ({:.1}%)",
                    result.fights_with_knockback_20ft,
                    percent(
                        u64::from(result.fights_with_knockback_20ft),
                        u64::from(total_runs),
                    )
                ));
                ui.label(format!(
                    "Average maximum one-side knockback: {:.1} ft | observed maximum: {:.1} ft",
                    result.avg_max_knockback_one_side_ft,
                    result.max_total_knockback_one_side_ft,
                ));
                ui.label(format!("Instant-kill criticals: {}", result.instakills));
            });

        ui.separator();
        ui.small("Definitions: direct hits beat the defence roll; shield blocks are attacks caught by the shield window; HP hits are attacks that remove at least 1 HP through either branch. Combat DPS divides total HP damage by total fight time, including closing time.");
    });
}

fn render_detailed_team_stats(ui: &mut egui::Ui, stats: &sim::DetailedTeamStats, total_runs: u32) {
    ui.strong("Outcome");
    ui.label(format!(
        "Wins: {} / {} ({:.1}%)",
        stats.wins,
        total_runs,
        stats.win_rate * 100.0,
    ));
    ui.label(format!(
        "95% confidence interval: {:.1}% – {:.1}%",
        stats.win_rate_ci_low * 100.0,
        stats.win_rate_ci_high * 100.0,
    ));
    match (stats.avg_winning_hp, stats.median_winning_hp) {
        (Some(average), Some(median)) => {
            ui.label(format!(
                "Winning HP: average {average:.1} | median {median}"
            ));
        }
        _ => {
            ui.label("Winning HP: n/a (no wins)");
        }
    }
    match (
        stats.avg_winning_duration_seconds,
        stats.median_winning_duration_seconds,
    ) {
        (Some(average), Some(median)) => {
            ui.label(format!(
                "Winning duration: average {average:.1}s | median {median}s"
            ));
        }
        _ => {
            ui.label("Winning duration: n/a (no wins)");
        }
    }

    ui.add_space(8.0);
    ui.strong("Offensive funnel");
    ui.label(format!(
        "Attacks: {} ({:.2} / fight)",
        stats.attack_attempts, stats.avg_attacks_per_fight,
    ));
    ui.label(format!(
        "Defence beaten: {} ({:.1}%)",
        stats.direct_hits,
        stats.direct_hit_rate * 100.0,
    ));
    ui.label(format!(
        "Shield blocks: {} ({:.1}%)",
        stats.shield_blocks,
        stats.shield_block_rate * 100.0,
    ));
    ui.label(format!(
        "Contact: {:.1}% | clean misses: {}",
        stats.contact_rate * 100.0,
        stats.misses,
    ));
    ui.label(format!(
        "HP-damaging hits: {} ({:.1}% of attacks)",
        stats.hp_hits,
        stats.hp_hit_rate * 100.0,
    ));
    ui.label(format!(
        "10+ft knockbacks: {} ({:.1}% of attacks)",
        stats.knockbacks_10ft,
        stats.knockback_10ft_rate_per_attack * 100.0,
    ))
    .on_hover_text(
        "Individual attacks, including counters, that inflict at least 10 feet of knockback.",
    );
    ui.label(format!(
        "Criticals: {} ({:.2}% / attack, {:.2}% / direct hit)",
        stats.critical_hits,
        stats.critical_rate_per_attack * 100.0,
        stats.critical_rate_per_direct_hit * 100.0,
    ));
    ui.label(format!("Killing blows: {}", stats.kills));
    if stats.eyesmite_available {
        ui.label(format!("Eyes smote: {}", stats.eyes_smote));
    }

    ui.add_space(8.0);
    ui.strong("Damage output");
    ui.label(format!(
        "HP damage: {:.2} / fight | combat DPS: {:.3}",
        stats.avg_hp_damage_per_fight, stats.combat_dps,
    ));
    ui.label(format!(
        "HP damage: {:.2} / attack | {:.2} / damaging hit",
        stats.hp_damage_per_attack, stats.hp_damage_per_hp_hit,
    ));
    ui.label(format!(
        "Damaging-hit distribution: median {} | p90 {} | p99 {}",
        stats.hp_damage_p50, stats.hp_damage_p90, stats.hp_damage_p99,
    ));

    ui.add_space(4.0);
    if stats.damage_by_source.is_empty() {
        ui.small("No damage sources recorded.");
    } else {
        egui::Grid::new(("damage_by_source", stats.team_id))
            .striped(true)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.strong("Source");
                ui.strong("HP / fight");
                ui.strong("Share");
                ui.strong("DPS");
                ui.end_row();
                for row in &stats.damage_by_source {
                    let label = row.source.to_string();
                    ui.allocate_ui_with_layout(
                        egui::vec2(180.0, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| { truncated_label(ui, label); },
                    );
                    ui.label(format!("{:.2}", row.avg_hp_damage_per_fight))
                        .on_hover_text(format!("{} total HP damage across all fights", row.total_hp_damage));
                    ui.label(format!("{:.1}%", row.damage_share * 100.0));
                    ui.label(format!("{:.3}", row.combat_dps));
                    ui.end_row();
                }
            });
    }

    ui.add_space(8.0);
    ui.strong("Timing and control");
    ui.label(format!(
        "First attack: {}",
        optional_seconds(stats.avg_first_attack_seconds),
    ));
    ui.label(format!(
        "Attack interval: {}",
        optional_seconds(stats.avg_attack_interval_seconds),
    ));
    ui.label(format!(
        "Trauma inflicted: {} fights ({:.1}%), {} events",
        stats.fights_with_trauma_inflicted,
        stats.trauma_chance_per_fight * 100.0,
        stats.trauma_events_inflicted,
    ));
    ui.label(format!(
        "Trauma downtime suffered: {:.2}s / fight",
        stats.avg_trauma_downtime_seconds,
    ));

    ui.add_space(8.0);
    ui.strong("Durability pipeline (per fight)");
    ui.label(format!(
        "Incoming raw {:.2} → armour prevented {:.2} → shield prevented {:.2} → HP lost {:.2}",
        stats.incoming_raw_damage_per_fight,
        stats.armor_prevented_per_fight,
        stats.shield_prevented_per_fight,
        stats.hp_damage_taken_per_fight,
    ));
    ui.label(format!(
        "Raw damage prevented: {:.1}%",
        stats.damage_prevention_rate * 100.0,
    ));
    if let Some(break_rate) = stats.shield_break_rate {
        ui.label(format!(
            "Shield broke: {} / {} fights ({:.1}%)",
            stats.fights_with_shield_break,
            stats.shield_fights,
            break_rate * 100.0,
        ));
        if let (Some(average_hits), Some(median_hits)) = (
            stats.avg_hits_shield_survived_before_break,
            stats.median_hits_shield_survived_before_break,
        ) {
            ui.label(format!(
                "Hits survived before break: average {average_hits:.2} | median {median_hits}"
            ));
        }
        if let (Some(average_seconds), Some(median_seconds)) = (
            stats.avg_shield_break_seconds,
            stats.median_shield_break_seconds,
        ) {
            ui.label(format!(
                "Time until break: average {average_seconds:.2}s | median {median_seconds}s"
            ));
        }
    } else {
        ui.label("Shield break chance: n/a (no shield equipped)");
    }
}

fn percent(numerator: u64, denominator: u64) -> f32 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f32 * 100.0 / denominator as f32
    }
}

fn optional_seconds(value: Option<f32>) -> String {
    value
        .map(|seconds| format!("{seconds:.2}s"))
        .unwrap_or_else(|| "n/a".to_string())
}

fn render_dps_test_tool(
    ui: &mut egui::Ui,
    player_names: &[String; 2],
    dps_attacker_idx: &mut usize,
    dps_defender_idx: &mut usize,
    dps_iterations: &mut u32,
    dps_duration_seconds: &mut u32,
    dps_seed: &mut u64,
    dps_result: &Option<DpsTestResult>,
    dps_sim_duration: Option<std::time::Duration>,
    run_dps_test: &mut bool,
) {
    *dps_attacker_idx = (*dps_attacker_idx).min(1);
    *dps_defender_idx = (*dps_defender_idx).min(1);
    if *dps_defender_idx == *dps_attacker_idx {
        *dps_defender_idx = 1usize.saturating_sub(*dps_attacker_idx);
    }
    let selected_attacker_idx = *dps_attacker_idx;
    let selected_defender_idx = *dps_defender_idx;
    ui.horizontal(|ui| {
        ui.label("Attacker");
        egui::ComboBox::from_id_source("dps_attacker")
            .selected_text(player_names[selected_attacker_idx].as_str())
            .show_ui(ui, |ui| {
                ui.selectable_value(dps_attacker_idx, 0, player_names[0].as_str());
                ui.selectable_value(dps_attacker_idx, 1, player_names[1].as_str());
            });
        if *dps_defender_idx == *dps_attacker_idx {
            *dps_defender_idx = 1usize.saturating_sub(*dps_attacker_idx);
        }
        ui.label("Defender").on_hover_text("Defends normally, never attacks, and has unlimited HP.");
        egui::ComboBox::from_id_source("dps_defender")
            .selected_text(player_names[selected_defender_idx].as_str())
            .show_ui(ui, |ui| {
                ui.selectable_value(dps_defender_idx, 0, player_names[0].as_str());
                ui.selectable_value(dps_defender_idx, 1, player_names[1].as_str());
            });
        if *dps_defender_idx == *dps_attacker_idx {
            *dps_attacker_idx = 1usize.saturating_sub(*dps_defender_idx);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Iterations");
        ui.add(
            egui::DragValue::new(dps_iterations)
                .clamp_range(1..=u32::MAX)
                .speed(100.0),
        );
        ui.label("Duration (s)");
        ui.add(
            egui::DragValue::new(dps_duration_seconds)
                .clamp_range(1..=u32::MAX)
                .speed(5.0),
        );
        ui.label("Seed");
        ui.add(egui::DragValue::new(dps_seed).clamp_range(1..=u64::MAX));
    });
    if ui.button("Run DPS test").clicked() {
        *run_dps_test = true;
    }
    if let Some(result) = dps_result {
        let attacker_name = player_names[result.attacker_idx].as_str();
        let defender_name = player_names[result.defender_idx].as_str();
        ui.separator();
        ui.label(format!(
            "{attacker_name} attacking passive infinite-HP {defender_name}"
        ));
        ui.label(format!(
            "DPS: {:.2} over {} x {}s",
            result.dps, result.iterations, result.duration_seconds
        ));
        ui.label(format!(
            "Avg damage/run: {:.1} | Total damage: {}",
            result.avg_damage_per_run, result.total_damage
        ));
        ui.label(format!(
            "Avg attacks/run: {:.1} | Total attacks: {}",
            result.avg_attacks_per_run, result.attacks
        ));
        ui.label(format!(
            "Damage rolls: {} | Rolled avg: {:.1} | Landed avg: {:.1}",
            result.damage_rolls,
            if result.damage_rolls == 0 {
                0.0
            } else {
                result.total_rolled_damage as f64 / result.damage_rolls as f64
            },
            if result.damage_rolls == 0 {
                0.0
            } else {
                result.total_landed_damage as f64 / result.damage_rolls as f64
            }
        ));
        ui.label(format!(
            "Highest crit: {} | Highest non-crit: {} | Highest shield hit: {}",
            result.highest_crit_hit, result.highest_noncrit_hit, result.highest_shield_hit
        ));
        if result.instakills > 0 {
            ui.label(format!(
                "Instant-kill crits rolled: {} (target stayed alive)",
                result.instakills
            ));
        }
        if let Some(duration) = dps_sim_duration {
            ui.label(format!("Sim time: {:.2}s", duration.as_secs_f64()));
        }
    } else {
        ui.label("No DPS result yet.");
    }
}

fn render_wound_calculator(
    ui: &mut egui::Ui,
    wound_damage: &mut u32,
    days_until_point_healed: &mut f32,
    days: &mut u32,
    tended: &mut bool,
    fast_healer: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label("Wound");
        ui.add(
            egui::DragValue::new(wound_damage)
                .clamp_range(0..=u32::MAX)
                .speed(1.0),
        );
        let current_required_steps = if *wound_damage == 0 {
            0
        } else {
            required_healing_steps(*wound_damage, *fast_healer)
        };
        let steps_per_day = healing_steps_per_day(*tended);
        let current_required_days = current_required_steps as f32 / steps_per_day as f32;
        ui.label("Days until point healed");
        ui.add(
            egui::DragValue::new(days_until_point_healed)
                .clamp_range(0.0..=current_required_days)
                .speed(0.25)
                .fixed_decimals(2),
        );
        ui.label("Additional days");
        ui.add(
            egui::DragValue::new(days)
                .clamp_range(0..=u32::MAX)
                .speed(1.0),
        );
    });
    ui.horizontal(|ui| {
        ui.checkbox(tended, "Being tended").on_hover_text("Tended wounds heal 4 steps per day. Untended wounds heal 2.");
        ui.checkbox(fast_healer, "Fast Healer").on_hover_text("Each point heals half a day sooner. The final point heals in one step.");
    });
    ui.separator();

    let mut wounds = if *wound_damage == 0 {
        Vec::new()
    } else {
        let required_steps = required_healing_steps(*wound_damage, *fast_healer);
        let steps_per_day = healing_steps_per_day(*tended);
        let max_days_until_point_healed = required_steps as f32 / steps_per_day as f32;
        *days_until_point_healed =
            (*days_until_point_healed).clamp(0.0, max_days_until_point_healed);
        let remaining_steps =
            ((*days_until_point_healed * steps_per_day as f32).round() as u32).min(required_steps);
        let healing_progress_steps = required_steps.saturating_sub(remaining_steps);
        vec![Wound {
            damage: *wound_damage,
            healing_progress_steps,
        }]
    };
    heal_wounds(&mut wounds, *days, *fast_healer, *tended);
    let remaining = wounds.first().map(|wound| wound.damage).unwrap_or(0);
    let healed = wound_damage.saturating_sub(remaining);

    ui.label(format!("Healed: {healed}"));
    ui.label(format!("Remaining wound: {remaining}"));
    if let Some(wound) = wounds.first() {
        let required_steps = required_healing_steps(wound.damage, *fast_healer);
        let progress_steps = wound.healing_progress_steps.min(required_steps);
        let next_heal = required_steps.saturating_sub(progress_steps);
        let steps_per_day = healing_steps_per_day(*tended);
        let progress_days = progress_steps as f32 / steps_per_day as f32;
        let required_days = required_steps as f32 / steps_per_day as f32;
        let next_heal_days = next_heal as f32 / steps_per_day as f32;
        ui.label(format!(
            "Current progress: {} / {} days",
            format_healing_days(progress_days),
            format_healing_days(required_days)
        ));
        ui.label(format!(
            "Next point heals in {} days",
            format_healing_days(next_heal_days)
        ));
    } else {
        ui.label("The wound is fully healed.");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EssenceWoundResult {
    current_essence: u32,
    disorder_wound: u32,
    solar_wound: u32,
    lunar_wound: u32,
}

fn render_essence_wound_calculator(
    ui: &mut egui::Ui,
    maximum_essence: &mut u32,
    starting_essence: &mut u32,
    essence_change: &mut i64,
) {
    ui.horizontal(|ui| {
        ui.label("Maximum Essence");
        ui.add(
            egui::DragValue::new(maximum_essence)
                .clamp_range(0..=u32::MAX)
                .speed(10.0),
        );
        *starting_essence = (*starting_essence).min(*maximum_essence);
        ui.label("Starting Essence");
        ui.add(
            egui::DragValue::new(starting_essence)
                .clamp_range(0..=*maximum_essence)
                .speed(10.0),
        );
        ui.label("Change");
        ui.add(egui::DragValue::new(essence_change).speed(10.0));
    });

    let result = calculate_essence_wounds(*maximum_essence, *starting_essence, *essence_change);
    ui.small(format!(
        "Equilibrium: {}. Disorder Wound increases by 1 for each full 50 Essence from equilibrium.",
        format_equilibrium(*maximum_essence)
    ));
    ui.separator();

    ui.label(format!("Current Essence: {}", result.current_essence));
    ui.label(format!("Current Disorder Wound: {}", result.disorder_wound));
    if result.solar_wound > 0 {
        ui.label(format!("Solar Wound caused: {}", result.solar_wound));
    } else if result.lunar_wound > 0 {
        ui.label(format!("Lunar Wound caused: {}", result.lunar_wound));
    } else {
        ui.label("No Solar or Lunar Wound caused.");
    }
}

fn calculate_essence_wounds(
    maximum_essence: u32,
    starting_essence: u32,
    change: i64,
) -> EssenceWoundResult {
    let starting_essence = starting_essence.min(maximum_essence);
    let current_essence = (i128::from(starting_essence) + i128::from(change))
        .clamp(0, i128::from(maximum_essence)) as u32;
    let starting_disorder = disorder_wound(maximum_essence, starting_essence);
    let current_disorder = disorder_wound(maximum_essence, current_essence);
    let disorder_change = starting_disorder.abs_diff(current_disorder);
    let starts_below_equilibrium = u64::from(starting_essence) * 2 < u64::from(maximum_essence);
    let starts_above_equilibrium = u64::from(starting_essence) * 2 > u64::from(maximum_essence);

    EssenceWoundResult {
        current_essence,
        disorder_wound: current_disorder,
        solar_wound: if starts_below_equilibrium && current_essence > starting_essence {
            disorder_change
        } else {
            0
        },
        lunar_wound: if starts_above_equilibrium && current_essence < starting_essence {
            disorder_change
        } else {
            0
        },
    }
}

fn disorder_wound(maximum_essence: u32, essence: u32) -> u32 {
    let doubled_distance =
        (u64::from(essence.min(maximum_essence)) * 2).abs_diff(u64::from(maximum_essence));
    (doubled_distance / 100) as u32
}

fn format_equilibrium(maximum_essence: u32) -> String {
    if maximum_essence % 2 == 0 {
        (maximum_essence / 2).to_string()
    } else {
        format!("{}.5", maximum_essence / 2)
    }
}

fn healing_steps_per_day(tended: bool) -> u32 {
    if tended { 4 } else { 2 }
}

fn format_healing_days(days: f32) -> String {
    let mut formatted = format!("{days:.2}");
    while formatted.contains('.') && formatted.ends_with('0') {
        formatted.pop();
    }
    if formatted.ends_with('.') {
        formatted.pop();
    }
    formatted
}

fn derived_breakdown_icon(ui: &mut egui::Ui, breakdown: Option<&game_logic::StatBreakdown>) {
    let Some(breakdown) = breakdown else {
        return;
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let visuals = ui.style().interact(&response);
    ui.painter().circle_stroke(
        rect.center(),
        5.5,
        egui::Stroke::new(1.0, visuals.fg_stroke.color),
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "?",
        egui::FontId::proportional(9.0),
        visuals.fg_stroke.color,
    );
    if response.hovered() {
        egui::show_tooltip_for(
            ui.ctx(),
            response.id.with("__derived_breakdown"),
            &response.rect,
            |ui| {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(format!("Result: {}", breakdown.result)).strong());
                if !breakdown.lines.is_empty() {
                    ui.separator();
                    egui::Grid::new(ui.next_auto_id())
                        .num_columns(2)
                        .spacing([10.0, 3.0])
                        .show(ui, |ui| {
                            for line in &breakdown.lines {
                                ui.monospace(&line.value);
                                ui.label(&line.source);
                                ui.end_row();
                            }
                        });
                }
                if !breakdown.notes.is_empty() {
                    ui.separator();
                    for note in &breakdown.notes {
                        ui.label(note);
                    }
                }
            },
        );
    }
}

fn derived_stat_line(
    ui: &mut egui::Ui,
    text: impl Into<egui::WidgetText>,
    breakdown: Option<&game_logic::StatBreakdown>,
) {
    ui.horizontal(|ui| {
        ui.label(text);
        derived_breakdown_icon(ui, breakdown);
    });
}

fn numeric_comparison_editor(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    comparison: &mut NumericComparison,
) {
    egui::ComboBox::from_id_source(id)
        .selected_text(comparison.label())
        .show_ui(ui, |ui| {
            for option in NumericComparison::ALL {
                ui.selectable_value(comparison, option, option.label());
            }
        });
}

fn boolean_condition_editor(ui: &mut egui::Ui, id: impl std::hash::Hash, value: &mut bool) {
    egui::ComboBox::from_id_source(id)
        .selected_text(if *value { "True" } else { "False" })
        .show_ui(ui, |ui| {
            ui.selectable_value(value, true, "True");
            ui.selectable_value(value, false, "False");
        });
}

fn tactical_condition_editor(
    ui: &mut egui::Ui,
    id_prefix: &str,
    condition: &mut TacticalCondition,
    style_options: &[String],
) -> bool {
    let mut remove = false;
    ui.horizontal_wrapped(|ui| {
        let mut kind = match condition {
            TacticalCondition::Always => 0,
            TacticalCondition::MyHpPercent { .. } => 1,
            TacticalCondition::EnemyHpPercent { .. } => 2,
            TacticalCondition::DistanceFt { .. } => 3,
            TacticalCondition::ReachComparedToEnemy { .. } => 4,
            TacticalCondition::RetreatSpaceAvailable { .. } => 5,
            TacticalCondition::MyWeaponCanJab { .. } => 6,
            TacticalCondition::MyHasActiveShield { .. } => 7,
            TacticalCondition::EnemyWeaponGroup { .. } => 8,
            TacticalCondition::EnemyHasActiveShield { .. } => 9,
            TacticalCondition::EnemyArmorType { .. } => 10,
            TacticalCondition::EnemyCharging { .. } => 11,
            TacticalCondition::MyHasAttacked { .. } => 12,
            TacticalCondition::EngagedInMelee { .. } => 19,
            TacticalCondition::EnemyTimeToReachSeconds { .. } => 13,
            TacticalCondition::MyActiveStyle { .. } => 14,
            TacticalCondition::EnemyActiveStyle { .. } => 15,
            TacticalCondition::EnemyDr { .. } => 16,
            TacticalCondition::EnemyAttackSpeedSeconds { .. } => 17,
            TacticalCondition::EnemyAttackSpeedComparedToMine { .. } => 18,
        };
        let old_kind = kind;
        let labels = [
            "Always",
            "My HP %",
            "Enemy HP %",
            "Distance (ft)",
            "My reach vs enemy",
            "Retreat space",
            "My weapon can Jab",
            "My shield active",
            "Enemy weapon group",
            "Enemy shield active",
            "Enemy armor type",
            "Enemy charging",
            "I have attacked this combat",
            "Enemy time to reach (seconds)",
            "My active style",
            "Enemy active style",
            "Enemy DR",
            "Enemy attack speed (seconds)",
            "Enemy speed vs mine",
            "Engaged in melee",
        ];
        egui::ComboBox::from_id_source(format!("{id_prefix}_kind"))
            .selected_text(labels[kind])
            .show_ui(ui, |ui| {
                for (idx, label) in labels.iter().enumerate() {
                    ui.selectable_value(&mut kind, idx, *label);
                }
            });
        if kind != old_kind {
            *condition = match kind {
                1 => TacticalCondition::MyHpPercent {
                    comparison: NumericComparison::LessOrEqual,
                    value: 50.0,
                },
                2 => TacticalCondition::EnemyHpPercent {
                    comparison: NumericComparison::LessOrEqual,
                    value: 50.0,
                },
                3 => TacticalCondition::DistanceFt {
                    comparison: NumericComparison::LessOrEqual,
                    value: 10.0,
                },
                4 => TacticalCondition::ReachComparedToEnemy {
                    comparison: RelativeComparison::Greater,
                },
                5 => TacticalCondition::RetreatSpaceAvailable { value: true },
                6 => TacticalCondition::MyWeaponCanJab { value: true },
                7 => TacticalCondition::MyHasActiveShield { value: true },
                8 => TacticalCondition::EnemyWeaponGroup {
                    value: "Polearms".to_string(),
                    negated: false,
                },
                9 => TacticalCondition::EnemyHasActiveShield { value: true },
                10 => TacticalCondition::EnemyArmorType {
                    value: "Heavy".to_string(),
                    negated: false,
                },
                11 => TacticalCondition::EnemyCharging { value: true },
                12 => TacticalCondition::MyHasAttacked { value: true },
                19 => TacticalCondition::EngagedInMelee { value: true },
                13 => TacticalCondition::EnemyTimeToReachSeconds {
                    comparison: NumericComparison::Greater,
                    value: 3.0,
                },
                14 => TacticalCondition::MyActiveStyle {
                    style_id: String::new(),
                    negated: false,
                },
                15 => TacticalCondition::EnemyActiveStyle {
                    style_id: String::new(),
                    negated: false,
                },
                16 => TacticalCondition::EnemyDr {
                    comparison: NumericComparison::GreaterOrEqual,
                    value: 5.0,
                },
                17 => TacticalCondition::EnemyAttackSpeedSeconds {
                    comparison: NumericComparison::LessOrEqual,
                    value: 8.0,
                },
                18 => TacticalCondition::EnemyAttackSpeedComparedToMine {
                    comparison: SpeedComparison::Faster,
                },
                _ => TacticalCondition::Always,
            };
        }
        match condition {
            TacticalCondition::Always => {}
            TacticalCondition::MyHpPercent { comparison, value }
            | TacticalCondition::EnemyHpPercent { comparison, value } => {
                numeric_comparison_editor(ui, format!("{id_prefix}_cmp"), comparison);
                ui.add(
                    egui::DragValue::new(value)
                        .clamp_range(0.0..=100.0)
                        .suffix("%"),
                );
            }
            TacticalCondition::DistanceFt { comparison, value }
            | TacticalCondition::EnemyDr { comparison, value }
            | TacticalCondition::EnemyAttackSpeedSeconds { comparison, value }
            | TacticalCondition::EnemyTimeToReachSeconds { comparison, value } => {
                numeric_comparison_editor(ui, format!("{id_prefix}_cmp"), comparison);
                ui.add(egui::DragValue::new(value).clamp_range(0.0..=1000.0));
            }
            TacticalCondition::ReachComparedToEnemy { comparison } => {
                egui::ComboBox::from_id_source(format!("{id_prefix}_relative"))
                    .selected_text(match comparison {
                        RelativeComparison::Less => "shorter",
                        RelativeComparison::Equal => "equal",
                        RelativeComparison::Greater => "longer",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(comparison, RelativeComparison::Less, "shorter");
                        ui.selectable_value(comparison, RelativeComparison::Equal, "equal");
                        ui.selectable_value(comparison, RelativeComparison::Greater, "longer");
                    });
            }
            TacticalCondition::RetreatSpaceAvailable { value }
            | TacticalCondition::MyWeaponCanJab { value }
            | TacticalCondition::MyHasActiveShield { value }
            | TacticalCondition::EnemyHasActiveShield { value }
            | TacticalCondition::EnemyCharging { value }
            | TacticalCondition::MyHasAttacked { value }
            | TacticalCondition::EngagedInMelee { value } => {
                boolean_condition_editor(ui, format!("{id_prefix}_bool"), value);
            }
            TacticalCondition::EnemyWeaponGroup { value, negated } => {
                ui.checkbox(negated, "not");
                const GROUPS: [&str; 13] = [
                    "Unarmed",
                    "Axes",
                    "Basic",
                    "Blunt",
                    "Bows",
                    "Crossbows",
                    "Double",
                    "Ensnaring",
                    "Lashes",
                    "LargeSwords",
                    "SmallSwords",
                    "Polearms",
                    "Spears",
                ];
                egui::ComboBox::from_id_source(format!("{id_prefix}_weapon_group"))
                    .selected_text(value.as_str())
                    .show_ui(ui, |ui| {
                        for group in GROUPS {
                            ui.selectable_value(value, group.to_string(), group);
                        }
                    });
            }
            TacticalCondition::EnemyArmorType { value, negated } => {
                ui.checkbox(negated, "not");
                egui::ComboBox::from_id_source(format!("{id_prefix}_armor_type"))
                    .selected_text(value.as_str())
                    .show_ui(ui, |ui| {
                        for armor_type in ["None", "Light", "Medium", "Heavy"] {
                            ui.selectable_value(value, armor_type.to_string(), armor_type);
                        }
                    });
            }
            TacticalCondition::MyActiveStyle { style_id, negated }
            | TacticalCondition::EnemyActiveStyle { style_id, negated } => {
                ui.checkbox(negated, "not");
                egui::ComboBox::from_id_source(format!("{id_prefix}_active_style"))
                    .selected_text(if style_id.is_empty() {
                        "Select style"
                    } else {
                        style_id.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for style in style_options {
                            ui.selectable_value(style_id, style.clone(), style);
                        }
                    });
            }
            TacticalCondition::EnemyAttackSpeedComparedToMine { comparison } => {
                egui::ComboBox::from_id_source(format!("{id_prefix}_speed_relative"))
                    .selected_text(match comparison {
                        SpeedComparison::Faster => "faster",
                        SpeedComparison::Equal => "equal",
                        SpeedComparison::Slower => "slower",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(comparison, SpeedComparison::Faster, "faster");
                        ui.selectable_value(comparison, SpeedComparison::Equal, "equal");
                        ui.selectable_value(comparison, SpeedComparison::Slower, "slower");
                    });
            }
        }
        if ui.small_button("Remove condition").clicked() {
            remove = true;
        }
    });
    remove
}

fn tactical_action_editor(
    ui: &mut egui::Ui,
    id_prefix: &str,
    action: &mut TacticalAction,
    learned_styles: &[String],
    compatible_styles: &[String],
    pair_allowed: bool,
) {
    let mut kind = match action {
        TacticalAction::RetainWeaponStyle => 0,
        TacticalAction::NeutralWeaponStyle => 1,
        TacticalAction::UseWeaponStyle { .. } => 2,
        TacticalAction::NormalAttack => 3,
        TacticalAction::Jab => 4,
        TacticalAction::NeutralStance => 5,
        TacticalAction::FightDefensively { .. } => 6,
        TacticalAction::StandGround => 7,
        TacticalAction::GiveGround => 8,
        TacticalAction::ScamperBack => 9,
        TacticalAction::CalledShot => 10,
        TacticalAction::RetainWeaponSetup => 11,
        TacticalAction::EquipMelee => 12,
        TacticalAction::EquipRanged => 13,
    };
    let old_kind = kind;
    let labels = [
        "Retain style",
        "No weapon style",
        "Use learned style",
        "Normal attack",
        "Jab",
        "Neutral stance",
        "Fight defensively",
        "Stand ground",
        "Give Ground",
        "Scamper Back",
        "Called shot",
        "Retain equipment",
        "Equip melee setup",
        "Equip ranged setup",
    ];
    egui::ComboBox::from_id_source(format!("{id_prefix}_action"))
        .selected_text(labels[kind])
        .show_ui(ui, |ui| {
            for (idx, label) in labels.iter().enumerate() {
                ui.selectable_value(&mut kind, idx, *label);
            }
        });
    if kind != old_kind {
        *action = match kind {
            0 => TacticalAction::RetainWeaponStyle,
            1 => TacticalAction::NeutralWeaponStyle,
            2 => TacticalAction::UseWeaponStyle {
                style_ids: compatible_styles.first().cloned().into_iter().collect(),
            },
            3 => TacticalAction::NormalAttack,
            4 => TacticalAction::Jab,
            5 => TacticalAction::NeutralStance,
            6 => TacticalAction::FightDefensively { penalty: 2 },
            7 => TacticalAction::StandGround,
            8 => TacticalAction::GiveGround,
            9 => TacticalAction::ScamperBack,
            10 => TacticalAction::CalledShot,
            11 => TacticalAction::RetainWeaponSetup,
            12 => TacticalAction::EquipMelee,
            _ => TacticalAction::EquipRanged,
        };
    }
    match action {
        TacticalAction::FightDefensively { penalty } => {
            egui::ComboBox::from_id_source(format!("{id_prefix}_stance_penalty"))
                .selected_text(format!("-{penalty}/+{}", *penalty / 2))
                .show_ui(ui, |ui| {
                    for option in [2, 4, 6, 8] {
                        ui.selectable_value(penalty, option, format!("-{option}/+{}", option / 2));
                    }
                });
        }
        TacticalAction::UseWeaponStyle { style_ids } => {
            let mut selected = style_ids.join(" + ");
            egui::ComboBox::from_id_source(format!("{id_prefix}_style"))
                .selected_text(if selected.is_empty() {
                    "No compatible learned style"
                } else {
                    selected.as_str()
                })
                .show_ui(ui, |ui| {
                    for style in learned_styles {
                        let compatible = compatible_styles
                            .iter()
                            .any(|available| available.eq_ignore_ascii_case(style));
                        ui.add_enabled_ui(compatible, |ui| {
                            let label = if compatible {
                                style.clone()
                            } else {
                                format!("{style} — unavailable with current equipment")
                            };
                            ui.selectable_value(&mut selected, style.clone(), label);
                        });
                    }
                    if pair_allowed {
                        ui.selectable_value(
                            &mut selected,
                            "shield_of_blades + storm_of_blades".to_string(),
                            "shield_of_blades + storm_of_blades",
                        );
                    }
                });
            *style_ids = if selected.contains(" + ") {
                selected.split(" + ").map(str::to_string).collect()
            } else if selected.is_empty() {
                Vec::new()
            } else {
                vec![selected]
            };
        }
        _ => {}
    }
}

fn tactical_compatibility_warning(
    action: &TacticalAction,
    learned_styles: &[String],
    compatible_styles: &[String],
    pair_allowed: bool,
    weapon_can_jab: bool,
) -> Option<String> {
    match action {
        TacticalAction::Jab if !weapon_can_jab => {
            Some("Current weapon cannot Jab; this rule will be skipped.".to_string())
        }
        TacticalAction::UseWeaponStyle { style_ids }
            if style_ids.is_empty()
                || style_ids.iter().any(|style| {
                    !learned_styles
                        .iter()
                        .any(|learned| learned.eq_ignore_ascii_case(style))
                })
                || style_ids.iter().any(|style| {
                    !compatible_styles
                        .iter()
                        .any(|available| available.eq_ignore_ascii_case(style))
                })
                || (style_ids.len() == 2 && !pair_allowed) =>
        {
            Some(
                "Style is not compatible with this character; the rule is preserved but skipped."
                    .to_string(),
            )
        }
        _ => None,
    }
}

fn weapon_style_display_name(style_id: &str, talent_catalog: &TalentCatalog) -> String {
    talent_catalog
        .entries()
        .iter()
        .find(|talent| talent.id.eq_ignore_ascii_case(style_id))
        .map(|talent| talent.name.clone())
        .unwrap_or_else(|| style_id.to_string())
}

fn weapon_style_selection_label(style_ids: &[String], talent_catalog: &TalentCatalog) -> String {
    if style_ids.is_empty() {
        "No weapon style".to_string()
    } else {
        style_ids
            .iter()
            .map(|style| weapon_style_display_name(style, talent_catalog))
            .collect::<Vec<_>>()
            .join(" + ")
    }
}

fn render_weapon_setups_editor(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    weapons: &WeaponCatalog,
) {
    let mut enabled = player.ranged_weapon_setup.is_some();
    if ui
        .checkbox(&mut enabled, "Carry both a melee and a ranged weapon")
        .changed()
    {
        if enabled {
            let current = weapons.get(player.weapon_id);
            let ranged = current
                .filter(|w| game_logic::is_ranged_weapon(w))
                .or_else(|| {
                    weapons
                        .entries()
                        .iter()
                        .find(|w| game_logic::is_ranged_weapon(w))
                });
            if let Some(weapon) = ranged {
                player.ranged_weapon_setup = Some(sim::RangedWeaponSetup {
                    weapon: weapon.name.clone(),
                    material_tier: if current.is_some_and(game_logic::is_ranged_weapon) {
                        player.weapon_material_tier
                    } else {
                        0
                    },
                    projectile_material_tier: if current.is_some_and(game_logic::is_ranged_weapon) {
                        player.projectile_material_tier
                    } else {
                        0
                    },
                    iron: current.is_some_and(game_logic::is_ranged_weapon) && player.iron_weapon,
                    called_shot: Some(current.is_some_and(game_logic::is_ranged_weapon) && player.called_shot),
                    default_style_ids: if current.is_some_and(game_logic::is_ranged_weapon) {
                        player.default_weapon_style_ids.clone()
                    } else {
                        None
                    },
                    start_with: sim::WeaponSetup::Ranged,
                    auto_switch_to_melee: true,
                });
                if current.is_some_and(game_logic::is_ranged_weapon) {
                    if let Some((index, _)) = weapons
                        .entries()
                        .iter()
                        .enumerate()
                        .find(|(_, w)| w.name == "Fist")
                    {
                        player.weapon_id = weapons.id_from_index(index).unwrap();
                        player.two_hand_grip = false;
                        player.called_shot = false;
                        player.iron_weapon = false;
                        player.default_weapon_style_ids = Some(vec![]);
                    }
                }
            }
        } else {
            player.ranged_weapon_setup = None;
        }
    }
    let Some(mut setup) = player.ranged_weapon_setup.clone() else {
        return;
    };
    ui.group(|ui| {
        ui.strong("Ranged setup");
        egui::ComboBox::from_id_source(format!("{id_prefix}_carried_ranged"))
            .selected_text(&setup.weapon).show_ui(ui, |ui| {
                for weapon in weapons.entries().iter().filter(|w| game_logic::is_ranged_weapon(w)) {
                    ui.selectable_value(&mut setup.weapon, weapon.name.clone(), &weapon.name);
                }
            });
        material_tier_combo(ui, format!("{id_prefix}_carried_ranged_material"), "Weapon material", &mut setup.material_tier);
        material_tier_combo(ui, format!("{id_prefix}_carried_ammo_material"), "Ammo material", &mut setup.projectile_material_tier);
        if let Some(item) = weapons.entries().iter().find(|w| w.name == setup.weapon) {
            masterwork::weapon(ui, id_prefix, "Ranged masterwork", item, &mut player.masterwork.weapons);
        }
        ui.checkbox(&mut setup.iron, "Iron ranged weapon / projectile");
        egui::ComboBox::from_id_source(format!("{id_prefix}_starting_weapon_setup"))
            .selected_text(format!("Start with {}", setup.start_with.label())).show_ui(ui, |ui| {
                for side in [sim::WeaponSetup::Ranged, sim::WeaponSetup::Melee] {
                    ui.selectable_value(&mut setup.start_with, side, side.label());
                }
            });
        ui.checkbox(&mut setup.auto_switch_to_melee, "Automatically draw melee before engagement")
            .on_hover_text("Drop the ranged weapon instantly and begin the draw at the last safe second for an engagement attack. Equipment tactics override this setting.");
        ui.small("Dropping takes no time. Drawing uses the melee weapon's size. Switching after engagement adds a weapon-speed wait.");
    });
    player.ranged_weapon_setup = Some(setup);
    ui.strong("Melee setup");
    ui.small("Derived stats show the chosen starting setup. During combat, Status shows the active equipment.");
    ui.small("The weapon, offhand and shield below form the melee setup. Set styles and aiming in Combat Maneuvers. A dropped ranged weapon takes one second to pick up; locations are not tracked.");
}

fn render_called_shot_editor(ui: &mut egui::Ui, player: &mut PlayerConfig, weapon: &game_logic::WeaponPreset, label: &str) -> bool {
    let changed = ui.add_enabled_ui(!player.tactical_policy.enabled, |ui| {
        ui.checkbox(&mut player.called_shot, label).changed()
    }).inner;
    let (light, medium, heavy) = game_logic::called_shot_target_defense_bonuses_for_player(player);
    let penalty = game_logic::called_shot_self_defense_penalty_for_player(player);
    let delay = game_logic::called_shot_delay_expr_for_player(player, game_logic::is_ranged_weapon(weapon));
    ui.add(egui::Label::new(egui::RichText::new(format!(
        "Target defense: light +{light}, medium +{medium}, heavy +{heavy}."
    )).small()).wrap(true));
    ui.add(egui::Label::new(egui::RichText::new(format!(
        "Your defense: -{penalty}. Extra aiming time: {delay} seconds."
    )).small()).wrap(true));
    changed
}

fn render_ranged_combat_maneuvers(
    ui: &mut egui::Ui, id_prefix: &str, player: &mut PlayerConfig,
    weapons: &WeaponCatalog, armor: &ArmorCatalog, shields: &ShieldCatalog, talents: &TalentCatalog,
) {
    let Some(mut setup) = player.ranged_weapon_setup.clone() else { return; };
    match game_logic::player_for_ranged_setup(player, weapons, shields) {
        Ok(mut ranged) => {
            ui.group(|ui| {
                ui.strong(format!("Ranged setup — {}", setup.weapon));
                render_default_weapon_style_selector(ui, &format!("{id_prefix}_ranged"), &mut ranged, weapons, armor, shields, talents);
                let weapon = weapons.get(ranged.weapon_id).expect("validated ranged setup");
                if render_called_shot_editor(ui, &mut ranged, weapon, "Called shot (ranged setup)") {
                    setup.called_shot = Some(ranged.called_shot);
                }
                if ranged.tactical_policy.enabled {
                    ui.small("Called Shot is controlled by Tactical Directives.");
                }
            });
            setup.default_style_ids = ranged.default_weapon_style_ids;
            player.ranged_styles = ranged.ranged_styles;
            player.ranged_weapon_setup = Some(setup);
        }
        Err(error) => { ui.colored_label(Color32::YELLOW, error); }
    }
}

fn render_racial_talent_settings(ui: &mut egui::Ui, player: &mut PlayerConfig) {
    let arborite = player.race_id.as_deref() == Some("arborite");
    let has = |id: &str| player.talents.iter().any(|t| t.id == id && t.rank > 0);
    let woad = has("warrior_woad");
    let defiance = has("silent_defiance");
    let woad_race = arborite || player.race_id.as_deref() == Some("armeroci");
    if !woad_race && !woad { return; }
    ui.group(|ui| {
        ui.strong("Racial talent conditions");
        if arborite {
            ui.horizontal(|ui| { ui.label("Age (years)"); ui.add(egui::DragValue::new(&mut player.racial_talents.age_years).clamp_range(0..=65535)); });
            ui.small("Overcome Naivety requires age 501+. Its +3 Wisdom is applied to derived stats.");
            if player.talents.iter().any(|t| t.id == "arborhide" && t.rank > 0) {
                ui.small("Arborhide: phobia toward iron; iron weapons deal triple damage dice.");
            } else {
                ui.small("Iron anathema: iron burns on contact; iron weapons deal double damage dice.");
            }
            if player.environment.natural_surroundings { ui.small("Arborite: +50 Hiding and Sneaking in natural surroundings."); }
        }
        if woad_race || woad {
            ui.checkbox(&mut player.racial_talents.average_artistry_painting, "Average or better Artistry (painting)");
        }
        if woad {
            ui.add_enabled_ui(player.racial_talents.average_artistry_painting, |ui| {
                ui.checkbox(&mut player.racial_talents.warpaint_prepared, "Warpaint applied before combat (10 minutes)");
            });
            ui.small("The first hacking or piercing wound activates Warrior Woad once. After 5d12p seconds, both saves must succeed or you fall unconscious for about an hour.");
        }
        if defiance {
            ui.checkbox(&mut player.racial_talents.under_mental_compulsion, "Forced to act by a mental effect");
            ui.checkbox(&mut player.racial_talents.choose_silent_defiance, "Use Silent Defiance to hold completely still");
        }
    });
    ui.separator();
}

fn render_default_weapon_style_selector(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    weapon_catalog: &WeaponCatalog,
    armor_catalog: &ArmorCatalog,
    shield_catalog: &ShieldCatalog,
    talent_catalog: &TalentCatalog,
) {
    let learned = game_logic::learned_weapon_style_ids(player, talent_catalog);
    let compatible = game_logic::compatible_weapon_style_ids(
        player,
        talent_catalog,
        weapon_catalog,
        armor_catalog,
        shield_catalog,
    );
    let effective = game_logic::effective_default_weapon_style_ids(
        player,
        talent_catalog,
        weapon_catalog,
        armor_catalog,
        shield_catalog,
    );
    let inferred =
        game_logic::inferred_legacy_weapon_style_ids(player, talent_catalog, weapon_catalog);
    let selected = player
        .default_weapon_style_ids
        .clone()
        .map(hackmaster_sim::core::tactics::canonicalize_style_selection)
        .unwrap_or_else(|| inferred.clone());
    let pair_learned = learned
        .iter()
        .any(|style| style.eq_ignore_ascii_case("shield_of_blades"))
        && learned
            .iter()
            .any(|style| style.eq_ignore_ascii_case("storm_of_blades"))
        && game_logic::has_perfect_two_weapon_fighting_effect(player);
    let pair_compatible = game_logic::tactical_style_pair_allowed(player, &compatible);
    let selected_compatible = selected == effective;
    let selector_label = if player.tactical_policy.enabled {
        "Opening style"
    } else {
        "Default style"
    };

    ui.group(|ui| {
        ui.strong("Weapon Style");
        ui.horizontal_wrapped(|ui| {
            ui.label(selector_label);
            egui::ComboBox::from_id_source(format!("{id_prefix}_default_weapon_style"))
                .selected_text(weapon_style_selection_label(&selected, talent_catalog))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(selected.is_empty(), "No weapon style")
                        .clicked()
                    {
                        player.default_weapon_style_ids = Some(Vec::new());
                    }
                    for style in &learned {
                        let available = compatible
                            .iter()
                            .any(|candidate| candidate.eq_ignore_ascii_case(style));
                        let is_selected = selected.len() == 1
                            && selected[0].eq_ignore_ascii_case(style);
                        let name = weapon_style_display_name(style, talent_catalog);
                        ui.add_enabled_ui(available, |ui| {
                            let label = if available {
                                name
                            } else {
                                format!("{name} — unavailable with current equipment")
                            };
                            if ui.selectable_label(is_selected, label).clicked() {
                                player.default_weapon_style_ids = Some(vec![style.clone()]);
                            }
                        });
                    }
                    if pair_learned {
                        let pair = vec![
                            "shield_of_blades".to_string(),
                            "storm_of_blades".to_string(),
                        ];
                        let is_selected = selected == pair;
                        ui.add_enabled_ui(pair_compatible, |ui| {
                            let label = if pair_compatible {
                                "Shield of Blades + Storm of Blades"
                            } else {
                                "Shield of Blades + Storm of Blades — unavailable"
                            };
                            if ui.selectable_label(is_selected, label).clicked() {
                                player.default_weapon_style_ids = Some(pair);
                            }
                        });
                    }
                });
        });
        if player.tactical_policy.enabled {
            ui.small(
                "This style is active before combat and remains active until a directive changes it at an attack opportunity.",
            );
        } else {
            ui.small("This style remains active throughout combat.");
        }
        if player.default_weapon_style_ids.is_none() && !inferred.is_empty() {
            ui.small(format!(
                "Legacy preset default: {}. Choosing an option will save it explicitly.",
                weapon_style_selection_label(&inferred, talent_catalog)
            ));
        }
        if !selected_compatible {
            ui.colored_label(
                Color32::YELLOW,
                "The selected style is learned but incompatible with the current equipment. Combat falls back to no style.",
            );
        }
        if compatible.iter().any(|id| id == "kanian_impaler") {
            use sim::ImpalerDirection::*;
            ui.horizontal(|ui| {
                ui.label("Kanian Impaler launch");
                egui::ComboBox::from_id_source(format!("{id_prefix}_impaler_direction"))
                    .selected_text(player.impaler_direction.label())
                    .show_ui(ui, |ui| {
                        for direction in [Away, North, East, South, West] {
                            ui.selectable_value(&mut player.impaler_direction, direction, direction.label());
                        }
                    });
            }).response.on_hover_text("Choose the direction of a double or greater melee spear knock-back (20 ft or more).");
        }
        if compatible.iter().any(|id| id == "whistling_wind") {
            ui.horizontal(|ui| {
                ui.label("Whistling Wind pace");
                egui::ComboBox::from_id_source(format!("{id_prefix}_bow_pace"))
                    .selected_text(player.ranged_styles.whistling_wind_pace.label())
                    .show_ui(ui, |ui| {
                        for pace in [sim::BowPace::Walk, sim::BowPace::Jog, sim::BowPace::Run] {
                            ui.selectable_value(&mut player.ranged_styles.whistling_wind_pace, pace, pace.label());
                        }
                    });
            });
            ui.small("Running imposes -4 on your next attack and while you keep running. Start at a jog.");
        }
        if compatible.iter().any(|id| id == "gravesend") {
            ui.horizontal(|ui| {
                ui.label("Gravesend aim per shot");
                egui::ComboBox::from_id_source(format!("{id_prefix}_gravesend_aim"))
                    .selected_text(player.ranged_styles.gravesend_aim.label())
                    .show_ui(ui, |ui| {
                        for aim in [sim::GravesendAim::InvertRange, sim::GravesendAim::PierceArmor, sim::GravesendAim::ForceTrauma] {
                            ui.selectable_value(&mut player.ranged_styles.gravesend_aim, aim, aim.label());
                        }
                    });
            });
            ui.small("Extra aiming is added to every shot. Armor bypass retains natural and shield DR.");
        }
        if learned.is_empty() {
            ui.small("Learn weapon styles from the Talents tab to make them available here.");
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_tactics_editor(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    weapon_catalog: &WeaponCatalog,
    armor_catalog: &ArmorCatalog,
    shield_catalog: &ShieldCatalog,
    talent_catalog: &TalentCatalog,
    draft: &mut TacticalPolicy,
    presets: &mut Vec<TacticalPreset>,
    preset_index: &mut usize,
    preset_name: &mut String,
    message: &mut Option<String>,
    pending_load: &mut Option<usize>,
    confirm_overwrite: &mut bool,
    confirm_delete: &mut bool,
    locked: bool,
    applied: &mut bool,
) {
    let learned_styles = game_logic::learned_weapon_style_ids(player, talent_catalog);
    let mut compatible_styles = game_logic::compatible_weapon_style_ids(
        player,
        talent_catalog,
        weapon_catalog,
        armor_catalog,
        shield_catalog,
    );
    if let Ok(ranged) = game_logic::player_for_ranged_setup(player, weapon_catalog, shield_catalog) {
        for style in game_logic::compatible_weapon_style_ids(&ranged, talent_catalog, weapon_catalog, armor_catalog, shield_catalog) {
            if !compatible_styles.contains(&style) { compatible_styles.push(style); }
        }
    }
    let style_options = talent_catalog
        .entries()
        .iter()
        .filter(|talent| game_logic::is_weapon_style_category(&talent.category))
        .map(|talent| talent.id.clone())
        .collect::<Vec<_>>();
    let pair_allowed = game_logic::tactical_style_pair_allowed(player, &compatible_styles);
    let weapon_can_jab = weapon_catalog
        .get(player.weapon_id)
        .map(|weapon| weapon.jab_speed.is_some())
        .unwrap_or(false);

    if locked {
        ui.colored_label(
            Color32::YELLOW,
            "Editing is locked after combat begins. Reset the simulation to edit tactics.",
        );
    }
    if let Some(text) = message.as_ref() {
        ui.colored_label(Color32::LIGHT_RED, text);
    }

    ui.add_enabled_ui(!locked, |ui| {
        let enabled_changed = ui
            .checkbox(&mut draft.enabled, "Enable Tactical Directives")
            .on_hover_text("Rules are checked in order. The first legal match in each channel wins.")
            .changed();
        if enabled_changed {
            match apply_tactical_enabled_toggle(&mut player.tactical_policy, draft) {
                Ok(()) => {
                    *message = Some(if draft.enabled {
                        "Tactical directives enabled and applied. Existing simulation results were kept."
                            .to_string()
                    } else {
                        "Tactical directives disabled immediately. Existing simulation results were kept."
                            .to_string()
                    });
                    *applied = true;
                }
                Err(errors) => {
                    draft.enabled = player.tactical_policy.enabled;
                    *message = Some(errors.join(" "));
                }
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Preset");
            if presets.is_empty() {
                ui.label("No presets available");
            } else {
                *preset_index = (*preset_index).min(presets.len() - 1);
                egui::ComboBox::from_id_source(format!("{id_prefix}_tactical_preset"))
                    .selected_text(&presets[*preset_index].name)
                    .show_ui(ui, |ui| {
                        for (idx, preset) in presets.iter().enumerate() {
                            ui.selectable_value(preset_index, idx, &preset.name);
                        }
                    });
                if ui.button("Load").clicked() {
                    if *draft != player.tactical_policy {
                        *pending_load = Some(*preset_index);
                    } else {
                        let preset = &presets[*preset_index];
                        draft.rules = preset.rules.clone();
                        if let Some(opening_style_ids) = &preset.opening_style_ids {
                            player.default_weapon_style_ids = Some(opening_style_ids.clone());
                        }
                        *message = Some(format!(
                            "Loaded preset '{}'. Its tactics apply immediately.",
                            preset.name
                        ));
                        *applied = true;
                    }
                }
            }
        });
        if let Some(load_index) = *pending_load {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::YELLOW, "Discard unsaved draft and load preset?");
                if ui.button("Discard & Load").clicked() {
                    if let Some(preset) = presets.get(load_index) {
                        draft.rules = preset.rules.clone();
                        if let Some(opening_style_ids) = &preset.opening_style_ids {
                            player.default_weapon_style_ids = Some(opening_style_ids.clone());
                        }
                        *message = Some(format!(
                            "Loaded preset '{}'. Its tactics apply immediately.",
                            preset.name
                        ));
                        *applied = true;
                    }
                    *pending_load = None;
                }
                if ui.button("Keep Draft").clicked() {
                    *pending_load = None;
                }
            });
        }

        ui.horizontal_wrapped(|ui| {
            ui.label("Save as");
            ui.text_edit_singleline(preset_name);
            if ui.button("Save preset").clicked() {
                let name = preset_name.trim();
                if let Err(errors) = validate_policy(draft) {
                    *message = Some(errors.join(" "));
                } else if name.is_empty() {
                    *message = Some("Enter a preset name.".to_string());
                } else if presets
                    .iter()
                    .any(|preset| preset.name.eq_ignore_ascii_case(name))
                {
                    *confirm_overwrite = true;
                } else {
                    let previous = presets.clone();
                    presets.push(TacticalPreset {
                        name: name.to_string(),
                        opening_style_ids: Some(
                            player.default_weapon_style_ids.clone().unwrap_or_else(|| {
                                game_logic::inferred_legacy_weapon_style_ids(
                                    player,
                                    talent_catalog,
                                    weapon_catalog,
                                )
                            }),
                        ),
                        rules: draft.rules.clone(),
                    });
                    match data::save_tactical_presets(TACTICAL_PRESETS_PATH, presets) {
                        Ok(()) => {
                            *preset_index = presets.len() - 1;
                            *message = Some(format!("Saved preset '{name}'."));
                        }
                        Err(err) => {
                            *presets = previous;
                            *message = Some(format!("Could not save preset: {err}"));
                        }
                    }
                }
            }
            if !presets.is_empty() && ui.button("Rename selected").clicked() {
                let name = preset_name.trim();
                let duplicate = presets.iter().enumerate().any(|(idx, preset)| {
                    idx != *preset_index && preset.name.eq_ignore_ascii_case(name)
                });
                if name.is_empty() || duplicate {
                    *message = Some("Rename needs a non-empty, unique name.".to_string());
                } else {
                    let previous = presets.clone();
                    presets[*preset_index].name = name.to_string();
                    if let Err(err) = data::save_tactical_presets(TACTICAL_PRESETS_PATH, presets) {
                        *presets = previous;
                        *message = Some(format!("Could not rename preset: {err}"));
                    } else {
                        *message = Some(format!("Renamed preset to '{name}'."));
                    }
                }
            }
            if !presets.is_empty() && ui.button("Delete selected").clicked() {
                *confirm_delete = true;
            }
        });
        if *confirm_overwrite {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::YELLOW, "Overwrite the existing preset?");
                if ui.button("Overwrite").clicked() {
                    let previous = presets.clone();
                    if let Some(existing) = presets
                        .iter_mut()
                        .find(|preset| preset.name.eq_ignore_ascii_case(preset_name.trim()))
                    {
                        existing.opening_style_ids =
                            Some(player.default_weapon_style_ids.clone().unwrap_or_else(|| {
                                game_logic::inferred_legacy_weapon_style_ids(
                                    player,
                                    talent_catalog,
                                    weapon_catalog,
                                )
                            }));
                        existing.rules = draft.rules.clone();
                    }
                    match data::save_tactical_presets(TACTICAL_PRESETS_PATH, presets) {
                        Ok(()) => *message = Some("Preset overwritten.".to_string()),
                        Err(err) => {
                            *presets = previous;
                            *message = Some(format!("Could not overwrite preset: {err}"));
                        }
                    }
                    *confirm_overwrite = false;
                }
                if ui.button("Cancel").clicked() {
                    *confirm_overwrite = false;
                }
            });
        }
        if *confirm_delete && !presets.is_empty() {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::YELLOW, "Delete the selected preset?");
                if ui.button("Delete permanently").clicked() {
                    let previous = presets.clone();
                    let removed_name = presets[*preset_index].name.clone();
                    presets.remove(*preset_index);
                    match data::save_tactical_presets(TACTICAL_PRESETS_PATH, presets) {
                        Ok(()) => {
                            *preset_index = (*preset_index).min(presets.len().saturating_sub(1));
                            *message = Some(format!("Deleted preset '{removed_name}'."));
                        }
                        Err(err) => {
                            *presets = previous;
                            *message = Some(format!("Could not delete preset: {err}"));
                        }
                    }
                    *confirm_delete = false;
                }
                if ui.button("Cancel").clicked() {
                    *confirm_delete = false;
                }
            });
        }

        ui.separator();
        enum RuleEdit {
            MoveUp(usize),
            MoveDown(usize),
            Duplicate(usize),
            Delete(usize),
        }
        let mut edit = None;
        for index in 0..draft.rules.len() {
            ui.push_id(format!("{id_prefix}_tactical_rule_{index}"), |ui| {
                let rule = &mut draft.rules[index];
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut rule.enabled, "");
                        ui.strong(format!(
                            "{}. {} - {}",
                            index + 1,
                            rule.decision.label().to_ascii_uppercase(),
                            rule.action.channel().label().to_ascii_uppercase()
                        ));
                        if ui.small_button("Up").clicked() {
                            edit = Some(RuleEdit::MoveUp(index));
                        }
                        if ui.small_button("Down").clicked() {
                            edit = Some(RuleEdit::MoveDown(index));
                        }
                        if ui.small_button("Duplicate").clicked() {
                            edit = Some(RuleEdit::Duplicate(index));
                        }
                        if ui.small_button("Delete").clicked() {
                            edit = Some(RuleEdit::Delete(index));
                        }
                    });
                    let mut remove_condition = None;
                    for condition_index in 0..rule.conditions.len() {
                        let prefix = format!("{id_prefix}_r{index}_c{condition_index}");
                        if tactical_condition_editor(
                            ui,
                            &prefix,
                            &mut rule.conditions[condition_index],
                            &style_options,
                        ) {
                            remove_condition = Some(condition_index);
                        }
                    }
                    if let Some(condition_index) = remove_condition {
                        rule.conditions.remove(condition_index);
                    }
                    if rule.conditions.len() < MAX_TACTICAL_CONDITIONS
                        && ui.small_button("+ Add AND condition").clicked()
                    {
                        rule.conditions.push(TacticalCondition::Always);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("THEN");
                        tactical_action_editor(
                            ui,
                            &format!("{id_prefix}_r{index}"),
                            &mut rule.action,
                            &learned_styles,
                            &compatible_styles,
                            pair_allowed,
                        );
                        rule.decision = rule.action.decision_point();
                    });
                    if let Some(warning) = tactical_compatibility_warning(
                        &rule.action,
                        &learned_styles,
                        &compatible_styles,
                        pair_allowed,
                        weapon_can_jab,
                    ) {
                        ui.colored_label(Color32::YELLOW, warning);
                    }
                });
            });
        }
        if let Some(edit) = edit {
            match edit {
                RuleEdit::MoveUp(index) if index > 0 => draft.rules.swap(index, index - 1),
                RuleEdit::MoveDown(index) if index + 1 < draft.rules.len() => {
                    draft.rules.swap(index, index + 1)
                }
                RuleEdit::Duplicate(index) => {
                    let rule = draft.rules[index].clone();
                    draft.rules.insert(index + 1, rule);
                }
                RuleEdit::Delete(index) => {
                    draft.rules.remove(index);
                }
                _ => {}
            }
        }
        if ui.button("+ Add rule").clicked() {
            draft.rules.push(TacticalRule::new(
                TacticalAction::NormalAttack,
                vec![TacticalCondition::Always],
            ));
        }
        match apply_tactical_ui_policy(&mut player.tactical_policy, draft) {
            Ok(true) => {
                *message = Some(if draft.enabled {
                    "Tactical changes applied immediately.".to_string()
                } else {
                    "Tactical changes saved; directives are currently disabled.".to_string()
                });
                *applied = true;
            }
            Ok(false) => {}
            Err(errors) => {
                *message = Some(errors.join(" "));
            }
        }
    });
}

fn equipment_weapon_stats(ui: &mut egui::Ui, weapon: &game_logic::WeaponPreset, improved: bool) {
    let speed = if improved { weapon.speed.to_string() } else { weapon.speed_label.clone() };
    let jab = weapon.jab_speed.map(|s| format!(" (jab {s})")).unwrap_or_default();
    ui.label(format!("Speed {speed}{jab} | Damage {} | Reach/Range {}", weapon.damage_expr,
        if improved && !game_logic::is_ranged_weapon(weapon) { format!("{} ft", weapon.reach_ft) } else { weapon.reach_label.clone() }));
    if improved {
        ui.small(format!("{:?} · {} lb · Melee reach {} ft · DR penetration {}",
            weapon.size, weapon.weight_lbs, weapon.reach_ft, weapon.armor_pen));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_player_editor(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    player_color: &mut Color32,
    opponent: &PlayerConfig,
    weapon_catalog: &WeaponCatalog,
    armor_catalog: &ArmorCatalog,
    shield_catalog: &ShieldCatalog,
    race_catalog: &[RaceSpec],
    talent_catalog: &TalentCatalog,
    npc_presets: &NpcPresetCatalog,
    fighter_presets: &mut FighterPresetCatalog,
    preset_message: &mut Option<String>,
    active_tab: &mut PlayerEditorTab,
    fighter_tool: &mut FighterTool,
    talent_filter: &mut TalentFilter,
    damage_plot_iterations: &mut String,
    damage_roll_plot: &mut Option<DamageRollPlotData>,
    plot_request: &mut Option<usize>,
    derived_cache: &mut Option<DerivedCache>,
    macro_panel: &mut macros::MacroPanel,
    player_names: &[String; 2],
    dps_attacker_idx: &mut usize,
    dps_defender_idx: &mut usize,
    dps_iterations: &mut u32,
    dps_duration_seconds: &mut u32,
    dps_seed: &mut u64,
    dps_result: &Option<DpsTestResult>,
    dps_sim_duration: Option<std::time::Duration>,
    run_dps_test: &mut bool,
    tactical_draft: &mut TacticalPolicy,
    tactical_presets: &mut Vec<TacticalPreset>,
    tactical_preset_index: &mut usize,
    tactical_preset_name: &mut String,
    tactical_message: &mut Option<String>,
    tactical_pending_load: &mut Option<usize>,
    tactical_confirm_overwrite: &mut bool,
    tactical_confirm_delete: &mut bool,
    tactics_locked: bool,
    tactics_applied: &mut bool,
) {
    if weapon_catalog.is_empty() {
        ui.label("Weapon catalog is empty.");
        return;
    }
    game_logic::migrate_legacy_spells(player);
    game_logic::sanitize_player_ids(
        player,
        weapon_catalog,
        armor_catalog,
        shield_catalog,
        talent_catalog,
    );
    if let Some(weapon) = weapon_catalog.get(player.weapon_id) {
        if weapon.jab_speed.is_none() {
            player.use_jab = false;
        }
    }

    render_player_editor_tabs(ui, id_prefix, active_tab);
    let section = if *active_tab == PlayerEditorTab::Tools {
        ui.horizontal_wrapped(|ui| {
            for tool in FighterTool::ALL {
                ui.selectable_value(fighter_tool, tool, tool.label());
            }
        });
        ui.separator();
        fighter_tool.label()
    } else {
        active_tab.label()
    };

    egui::ScrollArea::vertical()
        .id_source(format!("{id_prefix}_{section}_editor_tab_body"))
        .auto_shrink([false, false])
        .scroll_bar_visibility(if *active_tab == PlayerEditorTab::Core {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        } else {
            egui::scroll_area::ScrollBarVisibility::AlwaysVisible
        })
        .show(ui, |ui| match *active_tab {
        PlayerEditorTab::Core => {
            let slot = usize::from(id_prefix != "p1");
            let online = fighter_picker::snapshot(slot);
            let receipt_id = ui.make_persistent_id((id_prefix, "npc_talent_receipt"));
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(!online.busy, |ui| {
                    ui.label("Fighter preset");
                    if let Some(selection) = fighter_picker::show(ui, slot, player.fighter_preset, fighter_presets, &online) {
                        fighter_picker::detach(slot);
                        if let Some(id) = selection {
                            if let Some(preset) = fighter_presets.get(id) {
                                player.fighter_preset = Some(id);
                                apply_fighter_preset(
                                    player,
                                    preset,
                                    weapon_catalog,
                                    armor_catalog,
                                    shield_catalog,
                                    race_catalog,
                                );
                                *tactical_draft = player.tactical_policy.clone();
                                player.npc_preset = None;
                            }
                        } else {
                            reset_player_to_blank_slate(
                                player,
                                weapon_catalog,
                                armor_catalog,
                                shield_catalog,
                            );
                            *tactical_draft = player.tactical_policy.clone();
                        }
                    }
                });
                fighter_picker::save_space(ui, slot, &online);
                if player.fighter_preset.is_some() || !online.loaded_id.is_empty() {
                    player.npc_mode = None;
                }
                if player.npc_mode.is_none() {
                    ui.data_mut(|d| d.remove::<String>(receipt_id));
                }
                let mut enabled = player.npc_mode.is_some();
                let available = !online.busy && online.loaded_id.is_empty() && player.fighter_preset.is_none();
                if ui.add_enabled(available, egui::Checkbox::new(&mut enabled, "NPC Mode"))
                    .on_disabled_hover_text("Select None under Fighter preset to use NPC Mode.")
                    .changed()
                {
                    player.npc_mode = enabled.then(NpcMode::default);
                    if enabled {
                        player.npc_preset = None;
                        player.apply_npc_progression(race_catalog);
                    }
                }
            });
            #[cfg(target_arch = "wasm32")]
            cloud::character_actions(ui, slot, &online);
            if let Some(preset) = player.npc_preset.and_then(|id| npc_presets.get(id)) {
                player.name = preset.name.clone();
                ui.label(format!(
                    "Preset: HP {} | ATT {} | DEF {} | DR {} | DMG +{} | TOP {}",
                    preset.hp,
                    preset.attack_bonus,
                    preset.defense_mod,
                    preset.armor_dr,
                    preset.damage_bonus,
                    preset.top
                ));
                if let Some(speed) = preset.speed_mod {
                    ui.label(format!("SP {speed:+}"));
                }
                if let Some(dr) = preset.shield_dr {
                    ui.label(format!("Shield DR {dr}"));
                }
            }

            let npc_active = player.npc_preset.is_some();
            ui.add_enabled_ui(!npc_active, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut player.name);
                    let name = player.name.trim();
                    let save_clicked = if npc_active || name.is_empty() {
                        ui.add_enabled(false, egui::Button::new("Save preset"));
                        false
                    } else if preset_name_belongs_to_other_fighter(player, fighter_presets) {
                        ui.menu_button("Save preset", |ui| {
                            let replace = ui.button(format!("Replace preset '{name}'")).clicked();
                            if replace {
                                ui.close_menu();
                            }
                            replace
                        }).inner.unwrap_or(false)
                    } else {
                        ui.button("Save preset").clicked()
                    };
                    if save_clicked {
                        let preset = fighter_preset_from_player(
                            player, weapon_catalog, armor_catalog, shield_catalog, name,
                        );
                        *preset_message = Some(match save_fighter_preset_with(
                            fighter_presets,
                            &mut player.fighter_preset,
                            preset,
                            |presets| data::save_fighter_presets(FIGHTER_PRESETS_PATH, presets),
                        ) {
                            Ok(()) => {
                                player.npc_mode = None;
                                format!("Saved fighter preset '{name}'.")
                            }
                            Err(err) => format!("Could not save fighter preset '{name}': {err}"),
                        });
                    }
                });
                if !race_catalog.is_empty() {
                    render_race_selector(ui, id_prefix, player, race_catalog, talent_catalog);
                }
                ui.horizontal(|ui| {
                    ui.label("Level");
                    if ui.add(egui::Slider::new(&mut player.level, 1..=20).step_by(1.0)).changed() {
                        player.apply_npc_progression(race_catalog);
                        ui.data_mut(|d| d.remove::<String>(receipt_id));
                    }
                    if player.npc_mode.is_some() && ui.button("Spend talent points")
                        .on_hover_text("Buy talents for this NPC's opening loadout, stats, and level. Unspent BP carry forward.")
                        .clicked()
                    {
                        let result = data::load_npc_talent_rules(talent_catalog).and_then(|rules|
                            rules.spend(player, weapon_catalog, armor_catalog, shield_catalog, race_catalog, talent_catalog)
                        );
                        let receipt = result.unwrap_or_else(|err| format!("Could not spend talent points: {err}"));
                        ui.data_mut(|d| d.insert_temp(receipt_id, receipt));
                    }
                });
                if player.npc_mode.is_some() {
                    if let Some(receipt) = ui.data(|d| d.get_temp::<String>(receipt_id)) {
                        ui.label(receipt);
                    }
                }
                ui.separator();
                ui.columns(2, |columns| {
                    let ui = &mut columns[0];
                    ui.label("Stats");
                    for (label, base, fractional) in [
                        ("STR", &mut player.strength_base, &mut player.strength_pct),
                        ("DEX", &mut player.dex_base, &mut player.dex_pct),
                        ("INT", &mut player.intelligence, &mut player.intelligence_pct),
                        ("WIS", &mut player.wisdom, &mut player.wisdom_pct),
                        ("CON", &mut player.constitution, &mut player.constitution_pct),
                        ("LKS", &mut player.looks, &mut player.looks_pct),
                        ("CHA", &mut player.charisma, &mut player.charisma_pct),
                    ] {
                        ability_percentile_editor(ui, label, base, fractional);
                    }
                    if npc_ability_controls(ui, player.npc_mode.as_mut()) {
                        player.apply_npc_abilities(race_catalog);
                        ui.data_mut(|d| d.remove::<String>(receipt_id));
                    }
                    ui.separator();
                    render_advancements(ui, id_prefix, &mut player.progression);
                    let archetype = player.npc_mode.as_mut().map(|mode| &mut mode.archetype);
                    let profiles = ap_archetypes().iter().map(|p| p.name.clone());
                    if npc_choice(ui, "AP archetype", archetype, profiles, Clone::clone) {
                        if let Some(progression) = player.npc_mode.as_ref().and_then(|m| m.advancement(player.level)) {
                            player.progression = progression;
                        }
                    }
                    render_weapon_masteries(&mut columns[1], id_prefix, player);
                    let skill = player.npc_mode.as_mut().map(|mode| &mut mode.weapon_skill);
                    if npc_choice(&mut columns[1], "Weapon skill", skill, WeaponSkill::ALL, |s| format!("{s:?}")) {
                        if let Some(mode) = &player.npc_mode {
                            player.apply_weapon_skill(mode.weapon_skill);
                        }
                    }
                });
            });
        }
        PlayerEditorTab::Gear => {
            let mut uses_projectiles = false;
            render_weapon_setups_editor(ui, id_prefix, player, weapon_catalog);
            ui.horizontal(|ui| {
                ui.label("Weapon");
                let mut selection = weapon_catalog.index_of(player.weapon_id);
                let selected_text = weapon_catalog
                    .get(player.weapon_id)
                    .map(|weapon| weapon.name.clone())
                    .unwrap_or_else(|| "Unknown".to_string());
                searchable_select(
                    ui,
                    format!("{id_prefix}_weapon"),
                    selected_text,
                    &mut selection,
                    weapon_catalog
                        .entries()
                        .iter()
                        .enumerate()
                        .map(|(idx, weapon)| (idx, weapon.name.clone(), player.ranged_weapon_setup.is_none() || !game_logic::is_ranged_weapon(weapon))),
                );
                if let Some(id) = weapon_catalog.id_from_index(selection) {
                    player.weapon_id = id;
                }
                let weapon = weapon_catalog.get(player.weapon_id).unwrap_or_else(|| {
                    weapon_catalog
                        .entries()
                        .first()
                        .expect("weapon catalog empty")
                });
                ui.checkbox(&mut player.iron_weapon, "Iron weapon")
                    .on_hover_text("Marks the striking weapon as iron for iron anathema. For ranged attacks, this refers to the projectile, not the bow. Independent of material tier.");
                game_logic::sanitize_projectile_tier(player, weapon);
                uses_projectiles = game_logic::weapon_uses_projectiles(weapon);
                material_tier_combo(
                    ui,
                    format!("{id_prefix}_weapon_material"),
                    "Weapon material",
                    &mut player.weapon_material_tier,
                );
                if uses_projectiles {
                    material_tier_combo(
                        ui,
                        format!("{id_prefix}_ammo_material"),
                        "Ammo material",
                        &mut player.projectile_material_tier,
                    );
                }
            });

            let weapon = weapon_catalog.get(player.weapon_id).unwrap_or_else(|| {
                weapon_catalog
                    .entries()
                    .first()
                    .expect("weapon catalog empty")
            });
            let primary_quality = masterwork::weapon(ui, id_prefix, "Weapon masterwork", weapon, &mut player.masterwork.weapons);
            let weapon = &*primary_quality.apply(weapon);
            let is_two_handed = weapon.handedness == WeaponHandedness::TwoHanded;
            let can_two_hand = game_logic::weapon_allows_two_handed_mode(weapon);
            if is_two_handed {
                player.two_hand_grip = true;
            } else if !can_two_hand {
                player.two_hand_grip = false;
            }
            let can_dualwield =
                weapon.handedness == WeaponHandedness::OneHanded && !player.two_hand_grip;
            let has_perfect_two_weapon_fighting =
                game_logic::has_perfect_two_weapon_fighting_effect(player);
            let was_offensive_dualwielding = player.offensive_dualwielding;
            let can_defensive_dualwield = can_dualwield
                && (has_perfect_two_weapon_fighting || !player.offensive_dualwielding);
            let can_offensive_dualwield = can_dualwield
                && (has_perfect_two_weapon_fighting || !player.defensive_dualwielding);
            if !can_dualwield {
                player.defensive_dualwielding = false;
                player.offensive_dualwielding = false;
                if !game_logic::evonia_offhand_allowed(player, weapon) { player.offhand_weapon_id = None; }
            }
            if !has_perfect_two_weapon_fighting {
                if player.defensive_dualwielding {
                    player.offensive_dualwielding = false;
                }
                if player.offensive_dualwielding {
                    player.defensive_dualwielding = false;
                }
            }
            if player.talents.iter().any(|talent| talent.id == "one_path") {
                ui.checkbox(&mut player.one_path_piercing, "One Path: piercing strikes").on_hover_text("Unchecked: crushing strikes with 5 DR penetration. Checked: piercing strikes, with criticals on precise called shots.");
            }
            equipment_weapon_stats(ui, weapon, primary_quality != Default::default());
            if player.two_hand_grip && can_two_hand {
                ui.label("Two-hand grip: +3 damage, +2 speed");
            }
            ui.horizontal(|ui| {
                let enabled = can_two_hand && !is_two_handed;
                ui.add_enabled_ui(enabled, |ui| {
                    ui.checkbox(&mut player.two_hand_grip, "Two-hand grip");
                });
                if is_two_handed {
                    ui.label("Required");
                } else if !can_two_hand {
                    ui.label("Unavailable");
                }
            });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(can_defensive_dualwield, |ui| {
                    ui.checkbox(&mut player.defensive_dualwielding, "Defensive dualwielding");
                });
                if !can_defensive_dualwield {
                    ui.label("Unavailable");
                }
            });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(can_offensive_dualwield, |ui| {
                    ui.checkbox(&mut player.offensive_dualwielding, "Offensive dualwielding");
                });
                if !can_offensive_dualwield {
                    ui.label("Unavailable");
                }
            });
            if player.defensive_dualwielding {
                ui.label(
                    "Defensive dualwielding: both weapons contribute Defense mastery",
                );
            }
            if player.offensive_dualwielding {
                ui.label("Offensive dualwielding: alternate primary/offhand attacks");
            }
            if player.offensive_dualwielding && !was_offensive_dualwielding {
                player.offhand_weapon_id =
                    game_logic::default_offhand_weapon_id(player, weapon, weapon_catalog);
            }

            let npc_active = player.npc_preset.is_some();
            ui.add_enabled_ui(!npc_active, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Armor");
                    let mut selection = armor_catalog.index_of(player.armor_id);
                    searchable_select(
                        ui,
                        format!("{id_prefix}_armor"),
                        armor_display_name(armor_catalog.get(player.armor_id)),
                        &mut selection,
                        armor_catalog
                            .entries()
                            .iter()
                            .enumerate()
                            .map(|(idx, armor)| (idx, armor.label.clone(), true)),
                    );
                    if let Some(id) = armor_catalog.id_from_index(selection) {
                        player.armor_id = id;
                    }
                    material_tier_combo(
                        ui,
                        format!("{id_prefix}_armor_material"),
                        "Material",
                        &mut player.armor_material_tier,
                    );
                });
                if let Some(entry) = armor_catalog.get(player.armor_id) {
                    masterwork::armor(ui, id_prefix, entry, &mut player.masterwork.armor);
                }
                let selected_shield_allowed = shield_catalog
                    .get(player.shield_id)
                    .and_then(|entry| entry.shield.as_ref())
                    .map(|shield| {
                        game_logic::shield_option_allowed(
                            player,
                            weapon,
                            Some(shield),
                            talent_catalog,
                            weapon_catalog,
                        )
                    })
                    .unwrap_or(true);
                if !selected_shield_allowed {
                    player.shield_id = ShieldId::new(0);
                    player.shield_material_tier = 0;
                }
                let shield_allowed = shield_catalog.entries().iter().any(|entry| {
                    entry
                        .shield
                        .as_ref()
                        .map(|shield| {
                            game_logic::shield_option_allowed(
                                player,
                                weapon,
                                Some(shield),
                                talent_catalog,
                                weapon_catalog,
                            )
                        })
                        .unwrap_or(false)
                });
                ui.horizontal(|ui| {
                    ui.label("Shield");
                    let mut selection = shield_catalog.index_of(player.shield_id);
                    let selected_name = shield_catalog
                        .get(player.shield_id)
                        .map(|entry| entry.label.as_str())
                        .unwrap_or("None");
                    ui.add_enabled_ui(shield_allowed, |ui| {
                        searchable_select(
                            ui,
                            format!("{id_prefix}_shield"),
                            selected_name,
                            &mut selection,
                            shield_catalog
                                .entries()
                                .iter()
                                .enumerate()
                                .map(|(idx, shield)| {
                                    let option_allowed = shield
                                        .shield
                                        .as_ref()
                                        .map(|shield| {
                                            game_logic::shield_option_allowed(
                                                player,
                                                weapon,
                                                Some(shield),
                                                talent_catalog,
                                                weapon_catalog,
                                            )
                                        })
                                        .unwrap_or(true);
                                    (idx, shield.label.clone(), option_allowed)
                                }),
                        );
                    });
                    if let Some(id) = shield_catalog.id_from_index(selection) {
                        player.shield_id = id;
                    }
                    let shield_selected = player.shield_id.index() > 0;
                    if !shield_selected {
                        player.shield_material_tier = 0;
                    }
                    ui.add_enabled_ui(shield_allowed && shield_selected, |ui| {
                        material_tier_combo(
                            ui,
                            format!("{id_prefix}_shield_material"),
                            "Material",
                            &mut player.shield_material_tier,
                        );
                    });
                    if !shield_allowed {
                        ui.label("Unavailable");
                    } else if !selected_shield_allowed {
                        ui.label("Only bucklers and small shields are allowed.");
                    }
                });
                if let Some(shield) = shield_catalog.get(player.shield_id).and_then(|entry| entry.shield.as_ref()) {
                    masterwork::shield(ui, id_prefix, shield, &mut player.masterwork.shields);
                }
                ui.horizontal(|ui| {
                    ui.label("Offhand weapon");
                    let evonia_loadout = game_logic::evonia_offhand_allowed(player, weapon);
                    let offhand_loadout_possible = evonia_loadout || (weapon.handedness == WeaponHandedness::OneHanded && !player.two_hand_grip);
                    let can_use_offhand = evonia_loadout || ((player.offensive_dualwielding || player.defensive_dualwielding) && offhand_loadout_possible);
                    if !offhand_loadout_possible {
                        player.offhand_weapon_id = None;
                    }
                    ui.add_enabled_ui(can_use_offhand, |ui| {
                        let mut selection = player
                            .offhand_weapon_id
                            .map(|id| weapon_catalog.index_of(id));
                        let selected_name = selection
                            .and_then(|idx| weapon_catalog.entries().get(idx))
                            .map(|weapon| weapon.name.as_str())
                            .unwrap_or("None");
                        searchable_select(
                            ui,
                            format!("{id_prefix}_offhand"),
                            selected_name,
                            &mut selection,
                            std::iter::once((None, "None".to_string(), true)).chain(
                                weapon_catalog
                                    .entries()
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, secondary)| game_logic::offhand_option_allowed(player, weapon, secondary))
                                    .map(|(idx, weapon)| (Some(idx), weapon.name.clone(), true)),
                            ),
                        );
                        player.offhand_weapon_id =
                            selection.and_then(|idx| weapon_catalog.id_from_index(idx));
                    });
                    let offhand = player
                        .offhand_weapon_id
                        .and_then(|id| weapon_catalog.get(id));
                    let offhand_enabled = offhand.is_some() && can_use_offhand;
                    ui.add_enabled_ui(offhand_enabled, |ui| {
                        ui.checkbox(&mut player.offhand_iron_weapon, "Iron offhand weapon")
                            .on_hover_text("For a ranged offhand, marks the projectile as iron.");
                        material_tier_combo(
                            ui,
                            format!("{id_prefix}_offhand_material"),
                            "Material",
                            &mut player.offhand_weapon_material_tier,
                        );
                        if offhand
                            .map(game_logic::weapon_uses_projectiles)
                            .unwrap_or(false)
                        {
                            material_tier_combo(
                                ui,
                                format!("{id_prefix}_offhand_ammo_material"),
                                "Ammo material",
                                &mut player.offhand_projectile_material_tier,
                            );
                        } else {
                            player.offhand_projectile_material_tier = 0;
                        }
                    });
                    if !can_use_offhand {
                        ui.label("Unavailable");
                    }
                });
                if let Some(offhand_id) = player.offhand_weapon_id {
                    if let Some(offhand) = weapon_catalog.get(offhand_id) {
                        let quality = masterwork::weapon(ui, id_prefix, "Offhand masterwork", offhand, &mut player.masterwork.offhand);
                        equipment_weapon_stats(ui, &quality.apply(offhand), quality != Default::default());
                    }
                } else {
                    player.offhand_weapon_material_tier = 0;
                    player.offhand_projectile_material_tier = 0;
                }
            });
        }
        PlayerEditorTab::CombatManeuvers => {
            let weapon = weapon_catalog.get(player.weapon_id).unwrap_or_else(|| {
                weapon_catalog
                    .entries()
                    .first()
                    .expect("weapon catalog empty")
            });
            if player.ranged_weapon_setup.is_some() {
                render_ranged_combat_maneuvers(
                    ui, id_prefix, player, weapon_catalog, armor_catalog, shield_catalog, talent_catalog,
                );
                ui.separator();
                ui.strong(format!("Melee setup — {}", weapon.name));
            }
            render_default_weapon_style_selector(
                ui,
                id_prefix,
                player,
                weapon_catalog,
                armor_catalog,
                shield_catalog,
                talent_catalog,
            );
            ui.separator();
            let has_jab = weapon.jab_speed.is_some();
            let tactics_controlled = player.tactical_policy.enabled;
            ui.label("Toggle to always attempt maneuvers when eligible.");
            if tactics_controlled {
                ui.colored_label(
                    Color32::LIGHT_BLUE,
                    "Jab, Called shot, Fight Defensively, Give Ground, and Scamper Back are controlled by Tactical Directives.",
                );
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(has_jab && !tactics_controlled, |ui| {
                    ui.checkbox(&mut player.use_jab, "Jab");
                });
                if !has_jab {
                    ui.label("Unavailable");
                } else if tactics_controlled {
                    ui.label("Controlled by Tactical Directives");
                }
            });
            if player.use_jab {
                if let Some(jab_special) = weapon.jab_special_expr.as_ref() {
                    ui.label(format!(
                        "Jab special damage: {jab_special} (non-penetrating)"
                    ));
                } else {
                    ui.label("Jab damage: half, non-penetrating");
                }
            }
            ui.checkbox(&mut player.hold_at_bay, "Hold at bay");
            let called_shot_label = if player.ranged_weapon_setup.is_some() { "Called shot (melee setup)" } else { "Called shot" };
            render_called_shot_editor(ui, player, weapon, called_shot_label);
            ui.horizontal(|ui| {
                let can_power_attack =
                    game_logic::power_attack_available_for_player(player, weapon);
                ui.add_enabled_ui(can_power_attack, |ui| {
                    ui.checkbox(&mut player.power_attack, "Power attack");
                });
                if can_power_attack {
                    ui.label("Ignores positive INT/DEX attack bonuses and doubles Strength damage");
                } else {
                    player.power_attack = false;
                    ui.label("Requires Power Attack, STR 13+, and a non-small melee weapon");
                }
            });
            ui.separator();
            if ui.checkbox(&mut player.aggressive_attack, "Aggressive attack").changed() && player.aggressive_attack {
                player.use_jab = false;
                player.called_shot = false;
                player.power_attack = false;
                player.fight_defensively = false;
                player.hold_at_bay = false;
                player.charge = false;
                player.give_ground = false;
                player.scamper_back = false;
            }
            ui.checkbox(&mut player.charge, "Charge");
            ui.add_enabled_ui(false, |ui| {
                ui.checkbox(
                    &mut player.ready_against_charge,
                    "Ready against charge (NYI)",
                );
            });
            ui.add_enabled_ui(false, |ui| {
                ui.checkbox(&mut player.tactical_move, "Tactical move (NYI)");
            });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!tactics_controlled, |ui| {
                    ui.checkbox(&mut player.fight_defensively, "Fight defensively");
                });
                let mut penalty = game_logic::normalize_fight_defensively_penalty(
                    player.fight_defensively_penalty,
                );
                ui.add_enabled_ui(!tactics_controlled, |ui| {
                    searchable_select(
                        ui,
                        format!("{id_prefix}_fight_defensively_penalty"),
                        format!("-{penalty}/+{}", penalty / 2),
                        &mut penalty,
                        game_logic::FIGHT_DEFENSIVELY_PENALTY_OPTIONS
                            .into_iter()
                            .map(|option| (option, format!("-{option}/+{}", option / 2), true)),
                    );
                });
                player.fight_defensively_penalty = penalty;
            });
            ui.add_enabled_ui(false, |ui| {
                ui.checkbox(&mut player.full_parry, "Full parry (NYI)");
            });
            ui.add_enabled_ui(!tactics_controlled, |ui| {
                if ui.checkbox(&mut player.give_ground, "Give ground")
                    .on_hover_text("Retreat at walking speed: +5 Defense, -1 to your next Attack.")
                    .changed() && player.give_ground
                {
                    player.scamper_back = false;
                }
                if ui.checkbox(&mut player.scamper_back, "Scamper back")
                    .on_hover_text("Retreat at jogging speed: +5 Defense, -4 to your next Attack.")
                    .changed() && player.scamper_back
                {
                    player.give_ground = false;
                }
            });
            ui.checkbox(&mut player.decline_pursuit, "Do not pursue retreating opponents");
            ui.add_enabled_ui(false, |ui| {
                ui.checkbox(&mut player.fighting_withdrawal, "Fighting withdrawal (NYI)");
            });
            ui.add_enabled_ui(false, |ui| {
                ui.checkbox(&mut player.flee, "Flee (NYI)");
            });
            ui.checkbox(&mut player.mounted, "Mounted");
            if player.mounted {
                ui.label("Mounted combat conditions");
                ui.small("Conditions stay fixed for this simulation. Requires Average or better Riding.");
                ui.horizontal(|ui| {
                    ui.label("Mount");
                    let label = game_logic::MOUNT_TYPE_OPTIONS.iter()
                        .find(|(value, _)| *value == player.mounted_combat.mount).unwrap().1;
                    searchable_select(ui, format!("{id_prefix}_mount_type"), label,
                        &mut player.mounted_combat.mount,
                        game_logic::MOUNT_TYPE_OPTIONS.into_iter().map(|(v, label)| (v, label.to_string(), true)));
                });
                ui.horizontal(|ui| {
                    ui.label("Riding mastery");
                    let label = game_logic::RIDING_MASTERY_OPTIONS.iter()
                        .find(|(value, _)| *value == player.mounted_combat.riding).unwrap().1;
                    searchable_select(ui, format!("{id_prefix}_riding"), label,
                        &mut player.mounted_combat.riding,
                        game_logic::RIDING_MASTERY_OPTIONS.into_iter().map(|(v, label)| (v, label.to_string(), true)));
                });
                ui.horizontal(|ui| {
                    ui.label("Target size");
                    let label = game_logic::MOUNTED_TARGET_SIZE_OPTIONS.iter()
                        .find(|(value, _)| *value == player.mounted_combat.target_size).unwrap().1;
                    searchable_select(ui, format!("{id_prefix}_mounted_target_size"), label,
                        &mut player.mounted_combat.target_size,
                        game_logic::MOUNTED_TARGET_SIZE_OPTIONS.into_iter().map(|(v, label)| (v, label.to_string(), true)));
                });
                ui.small("Size override is useful for NPC presets without body-size data.");
                ui.checkbox(&mut player.mounted_combat.trot_or_faster, "Moving at a trot or faster");
                ui.label(format!("Mounted Defense: {:+}", game_logic::mounted_defense_bonus(player)));
                ui.small("Lance attacks are detected automatically from the weapon used.");
                ui.small("On a warhorse at trot or faster: double base lance dice, then add mounted and horse dice.");
                if let Some(weapon) = weapon_catalog.get(player.weapon_id) {
                    ui.label(format!("{}: mounted Attack {:+}", weapon.name,
                        game_logic::mounted_attack_bonus(player, weapon)));
                    ui.label(game_logic::mounted_damage_summary(player, weapon));
                }
                if let Some(weapon) = player.offhand_weapon_id.and_then(|id| weapon_catalog.get(id)) {
                    ui.label(format!("Offhand {}: mounted Attack {:+}", weapon.name,
                        game_logic::mounted_attack_bonus(player, weapon)));
                    ui.label(game_logic::mounted_damage_summary(player, weapon));
                }
            }
        }
        PlayerEditorTab::Misc => {
            let npc_active = player.npc_preset.is_some();
            if npc_active {
                ui.label("Disabled while NPC preset is active.");
            }
            ui.add_enabled_ui(!npc_active, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Base HP");
                    ui.add(egui::Slider::new(&mut player.base_hp, 1..=200).step_by(1.0));
                });
            });
            ui.horizontal(|ui| {
                ui.label("Color");
                ui.color_edit_button_srgba(player_color);
            });
            ui.horizontal(|ui| {
                ui.label("Move speed (ft/s)");
                ui.add(egui::Slider::new(&mut player.move_speed, 0.0..=40.0).step_by(5.0));
            });
            ui.separator();
            if let Some(race) = race_for_player(player, race_catalog) {
                ui.label(format!(
                    "Base HP {} | {}",
                    race.base_hp,
                    race_adjustment_summary(race)
                ));
                egui::CollapsingHeader::new("Race details")
                    .id_source(format!("{id_prefix}_race_details"))
                    .show(ui, |ui| {
                        if !race.description.is_empty() { ui.label(&race.description); }
                        if !race.plural.is_empty() { ui.label(format!("Plural: {}", race.plural)); }
                        if !race.other_names.is_empty() { ui.label(format!("Also known as: {}", race.other_names.join(", "))); }
                        if !race.native_languages.is_empty() { ui.label(format!("Native languages: {}", race.native_languages.join(", "))); }
                        for pro in &race.pros { ui.label(format!("+ {pro}")); }
                        for con in &race.cons { ui.label(format!("• {con}")); }
                    });
                if !npc_active {
                    ui.separator();
                }
            }
            ui.add_enabled_ui(!npc_active, |ui| {
                ui.label("Conditions");
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut player.environment.natural_surroundings,
                        "Natural surroundings",
                    );
                    ui.checkbox(&mut player.environment.bright_light, "Bright light");
                    ui.label("Temp C");
                    ui.add(egui::DragValue::new(&mut player.environment.temperature_c).speed(1));
                });
                ui.separator();
                ui.checkbox(&mut player.nearhuman_biped, "Nearhuman biped")
                    .on_hover_text("Eligible target for Assassination, regardless of size.");
                render_racial_talent_settings(ui, player);
                ui.separator();
                ui.label("Misc roll modifiers");
                let mut misc_row = |label: &str, value: &mut i32| {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.add(egui::DragValue::new(value).speed(1));
                    });
                };
                misc_row("All rolls", &mut player.misc_modifiers.all_roll_bonus);
                misc_row("Attack", &mut player.misc_modifiers.attack_bonus);
                misc_row("Defense", &mut player.misc_modifiers.defense_bonus);
                misc_row("Damage", &mut player.misc_modifiers.damage_bonus);
                misc_row("Initiative", &mut player.misc_modifiers.initiative_bonus);
                misc_row("Speed", &mut player.misc_modifiers.speed_mod_bonus);
                misc_row("Armor DR", &mut player.misc_modifiers.armor_dr_bonus);
                misc_row("HP", &mut player.misc_modifiers.hp_bonus);
                misc_row(
                    "Initiative die steps",
                    &mut player.misc_modifiers.initiative_die_bonus,
                );
            });
        }
        PlayerEditorTab::Talents => {
            let npc_active = player.npc_preset.is_some();
            if npc_active {
                ui.label("Disabled while NPC preset is active.");
            }
            egui::CollapsingHeader::new(format!("Current talents ({})", player.talents.len()))
                .id_source((id_prefix, "current_talents"))
                .default_open(false)
                .show(ui, |ui| {
                    let mut labels: Vec<_> = player.talents.iter()
                        .map(|selection| talent_display_label(selection, talent_catalog))
                        .collect();
                    if labels.is_empty() {
                        ui.label("None");
                    } else {
                        labels.sort();
                        for label in labels {
                            ui.label(label);
                        }
                    }
                });
            if !npc_active {
                ui.separator();
            }
            ui.add_enabled_ui(!npc_active, |ui| {
                ui.label("Talents");
                render_talent_selector(
                    ui,
                    id_prefix,
                    player,
                    weapon_catalog,
                    race_catalog,
                    talent_catalog,
                    talent_filter,
                );
            });
        }
        PlayerEditorTab::Magic => {
            render_magic_editor(ui, id_prefix, player);
            if ui.button("Apply spells and reset combat").clicked() { *tactics_applied = true; }
        },
        PlayerEditorTab::Derived => {
            let npc_active = player.npc_preset.is_some();
            if npc_active {
                ui.label("Derived stats ignored while NPC preset is active.");
                return;
            }
            if derived_cache
                .as_ref()
                .is_none_or(|cached| &cached.player != player || &cached.opponent != opponent)
            {
                let resolved = game_logic::resolve_player_stats(
                    player, weapon_catalog, armor_catalog, shield_catalog, npc_presets, talent_catalog,
                );
                let copy_line = derived_summary::format_summary(&resolved, armor_catalog, talent_catalog);
                let summary = resolved.summary;
                let combatant = resolved.combatant;
                let mut breakdowns = game_logic::derived_stat_breakdowns(
                    &resolved.config, weapon_catalog, armor_catalog, shield_catalog, talent_catalog,
                    &summary, &combatant,
                );
                let opponent_combatant = game_logic::build_combatant(
                    opponent, weapon_catalog, armor_catalog, shield_catalog, npc_presets, talent_catalog,
                );
                game_logic::apply_target_damage_breakdowns(
                    &mut breakdowns, &combatant, &opponent_combatant, summary.roll.is_ranged_weapon,
                );
                *derived_cache = Some(DerivedCache {
                    copy_line, clipboard: Default::default(),
                    player: player.clone(), opponent: opponent.clone(), summary,
                    combatant, opponent_combatant, breakdowns,
                });
            }
            let cached = derived_cache.as_mut().unwrap();
            ui.strong("Combat summary");
            ui.add(egui::Label::new(egui::RichText::new(&cached.copy_line).monospace()).wrap(true));
            if ui.button("Copy summary").clicked() {
                cached.clipboard.copy_text(ui.ctx(), cached.copy_line.clone());
            }
            cached.clipboard.show_status(ui);
            ui.separator();
            let summary = &cached.summary;
            let combatant = &cached.combatant;
            let opponent_combatant = &cached.opponent_combatant;
            let breakdowns = &cached.breakdowns;
            let derived = &summary.derived;
            let roll = &summary.roll;
            let defense = &summary.defense;
            ui.label("Derived");
            derived_stat_line(
                ui,
                format!(
                    "Hit points: {} (x{:.1})",
                    derived.hit_points, derived.health_mult
                ),
                breakdowns.get(game_logic::DerivedStatId::HitPoints),
            );
            derived_stat_line(
                ui,
                format!("Drain resistance: {}", derived.drain_resistance),
                breakdowns.get(game_logic::DerivedStatId::DrainResistance),
            );
            derived_stat_line(
                ui,
                format!(
                    "Threshold of Pain: {}",
                    combatant.sheet.vitals.threshold_of_pain
                ),
                breakdowns.get(game_logic::DerivedStatId::ThresholdOfPain),
            );
            derived_stat_line(
                ui,
                format!("Attack bonus: {}", derived.attack_bonus),
                breakdowns.get(game_logic::DerivedStatId::AttackBonus),
            );
            derived_stat_line(
                ui,
                format!("Attack bonus (effective): {}", roll.attack_bonus),
                breakdowns.get(game_logic::DerivedStatId::EffectiveAttackBonus),
            );
            derived_stat_line(
                ui,
                format!("Damage bonus (effective): {}", roll.strength_damage),
                breakdowns.get(game_logic::DerivedStatId::EffectiveDamageBonus),
            );
            derived_stat_line(
                ui,
                format!("Speed mod: {}", derived.speed_mod),
                breakdowns.get(game_logic::DerivedStatId::SpeedModifier),
            );
            derived_stat_line(
                ui,
                format!("Weapon speed: {:.1}", combatant.sheet.offense.weapon.speed),
                breakdowns.get(game_logic::DerivedStatId::MainhandWeaponSpeed),
            );
            if player.called_shot {
                let (called_shot_light_bonus, called_shot_medium_bonus, called_shot_heavy_bonus) =
                    game_logic::called_shot_target_defense_bonuses_for_player(player);
                let called_shot_target_bonus_vs_opponent =
                    game_logic::called_shot_target_defense_bonus_against_target(
                        player,
                        opponent,
                        armor_catalog,
                    );
                let called_shot_self_penalty =
                    game_logic::called_shot_self_defense_penalty_for_player(player);
                let called_shot_delay_expr =
                    game_logic::called_shot_delay_expr_for_player(player, roll.is_ranged_weapon);
                ui.label(format!(
                    "Called shot: target +{called_shot_target_bonus_vs_opponent} defense vs current target (light/medium/heavy +{called_shot_light_bonus}/+{called_shot_medium_bonus}/+{called_shot_heavy_bonus}), self -{called_shot_self_penalty} defense, speed +{called_shot_delay_expr}"
                ));
                if game_logic::called_shot_deceptive_defender_effect_active(opponent) {
                    ui.label(format!(
                        "Vs Deceptive Defender target: speed +{} and target +4 defense",
                        game_logic::CALLED_SHOT_DECEPTIVE_DEFENDER_DELAY_EXPR
                    ));
                }
            }
            if player.power_attack {
                ui.label("Power attack: positive INT/DEX attack bonuses ignored, Strength damage doubled");
            }
            derived_stat_line(
                ui,
                format!("Initiative mod: {}", derived.initiative_mod),
                breakdowns.get(game_logic::DerivedStatId::InitiativeModifier),
            );
            derived_stat_line(
                ui,
                format!("Base DV: {}", derived.base_dv),
                breakdowns.get(game_logic::DerivedStatId::BaseDefense),
            );
            if let Some(dv_with_shield) = defense.melee_with_shield_dv {
                derived_stat_line(
                    ui,
                    format!("DV (melee + shield): {}", dv_with_shield),
                    breakdowns.get(game_logic::DerivedStatId::MeleeDefense),
                );
            }
            derived_stat_line(
                ui,
                format!("Armor DR: {}", derived.armor_dr),
                breakdowns.get(game_logic::DerivedStatId::ArmorDr),
            );
            ui.label(format!("Shield DR: {}", combatant.sheet.defense.shield_dr))
                .on_hover_text("Damage reduction on a shield block.");
            derived_stat_line(
                ui,
                format!("Carry (none/light/med/heavy): {:?}", derived.carry_capacity),
                breakdowns.get(game_logic::DerivedStatId::CarryCapacity),
            );
            derived_stat_line(
                ui,
                format!("Load: {}", derived.load_category),
                breakdowns.get(game_logic::DerivedStatId::LoadCategory),
            );

            let attack_bonus = roll.attack_bonus;
            let strength_damage = roll.strength_damage;
            for (slot, label) in [(sim::WeaponSlot::Primary, "Main hand"), (sim::WeaponSlot::Secondary, "Off hand")] {
                let weapon = match slot {
                    sim::WeaponSlot::Primary => &combatant.sheet.offense.weapon,
                    sim::WeaponSlot::Secondary => {
                        let Some(hand) = combatant.sheet.offense.offhand.as_ref() else { continue; };
                        &hand.weapon
                    }
                };
                let ranged = sim::max_range_for_weapon_name(&weapon.name).is_some()
                    || weapon.range_bands_feet.is_some();
                let rule = sim::knockback_rule_for_attack(&combatant, &opponent_combatant,
                    Some(slot), ranged, false);
                ui.label(format!("{label} knockback vs current target: {} ft per {} impact damage", rule.feet_per_step(), rule.damage_per_step))
                    .on_hover_text(format!("Target threshold {} {:+} weapon/style {:+} mounted movement. Shield hits also use damage before reduction.",
                        rule.base_threshold, rule.weapon_adjustment, rule.mounted_adjustment));
            }
            ui.small("Charges double damage for knockback before calculating the distance.");
            let target_armor_dr = opponent_combatant.sheet.defense.armor_dr.max(0);
            let target_natural_dr = opponent_combatant.sheet.defense.natural_dr.max(0);
            let called_shot_target_bonus_vs_opponent =
                game_logic::called_shot_target_defense_bonus_against_target(
                    player,
                    opponent,
                    armor_catalog,
                );
            let (called_shot_light_bonus, called_shot_medium_bonus, called_shot_heavy_bonus) =
                game_logic::called_shot_target_defense_bonuses_for_player(player);
            let called_shot_mainhand_delay_expr = if player.called_shot {
                if game_logic::called_shot_deceptive_defender_effect_active(opponent) {
                    game_logic::CALLED_SHOT_DECEPTIVE_DEFENDER_DELAY_EXPR
                } else {
                    game_logic::called_shot_delay_expr_for_player(player, roll.is_ranged_weapon)
                }
            } else {
                ""
            };

            ui.separator();
            ui.label("Defense");
            if roll.is_ranged_weapon {
                derived_stat_line(
                    ui,
                    defense.ranged_roll_label.as_str(),
                    breakdowns.get(game_logic::DerivedStatId::RangedDefense),
                );
            } else {
                derived_stat_line(
                    ui,
                    defense.melee_roll_label.as_str(),
                    breakdowns.get(game_logic::DerivedStatId::MeleeDefense),
                );
            }
            for note in &defense.conditional_notes {
                ui.label(note);
            }
            ui.separator();
            ui.label("Mainhand");
            let weapon_shield_damage = sim::weapon_damage_expression(
                &combatant, &opponent_combatant, &combatant.sheet.offense.weapon,
                roll.is_ranged_weapon, true,
            );
            if player.called_shot {
                derived_stat_line(
                    ui,
                    format!(
                        "Weapon speed: {} + {} (called shot)",
                        combatant.sheet.offense.weapon.speed, called_shot_mainhand_delay_expr
                    ),
                    breakdowns.get(game_logic::DerivedStatId::MainhandWeaponSpeed),
                );
            } else {
                derived_stat_line(
                    ui,
                    format!("Weapon speed: {}", combatant.sheet.offense.weapon.speed),
                    breakdowns.get(game_logic::DerivedStatId::MainhandWeaponSpeed),
                );
            }
            derived_stat_line(
                ui,
                format!("Weapon shield damage: {}", weapon_shield_damage),
                breakdowns.get(game_logic::DerivedStatId::MainhandShieldDamage),
            );
            let mainhand_weapon = &combatant.sheet.offense.weapon;
            let attack_die = game_logic::combat_die_label(&combatant, 20, mainhand_weapon.attack_penetrates_early);
            let effective_damage_expr = sim::weapon_damage_expression(
                &combatant, &opponent_combatant, mainhand_weapon, roll.is_ranged_weapon, false,
            );
            let damage_roll = if mainhand_weapon.halves_damage_for_attack() {
                format!("({effective_damage_expr} + {strength_damage}) / 2")
            } else {
                format!("{effective_damage_expr} + {strength_damage}")
            };
            if player.called_shot {
                derived_stat_line(
                    ui,
                    format!(
                        "Attack roll: {attack_die} + {} (called shot: hit if > defense; precise at defense +{} vs current target armor, light/medium/heavy +{}/+{}/+{})",
                        attack_bonus,
                        called_shot_target_bonus_vs_opponent,
                        called_shot_light_bonus,
                        called_shot_medium_bonus,
                        called_shot_heavy_bonus
                    ),
                    breakdowns.get(game_logic::DerivedStatId::MainhandAttackRoll),
                );
                derived_stat_line(
                    ui,
                    format!(
                        "Damage roll: {} vs target DR {} on precise called shot (near-miss DR {}, AP {})",
                        damage_roll,
                        target_natural_dr,
                        target_armor_dr,
                        mainhand_weapon.armor_penetration
                    ),
                    breakdowns.get(game_logic::DerivedStatId::MainhandDamageRoll),
                );
            } else {
                derived_stat_line(
                    ui,
                    format!("Attack roll: {attack_die} + {attack_bonus}"),
                    breakdowns.get(game_logic::DerivedStatId::MainhandAttackRoll),
                );
                derived_stat_line(
                    ui,
                    format!(
                        "Damage roll: {} vs target DR {} (AP {})",
                        damage_roll, target_armor_dr, mainhand_weapon.armor_penetration
                    ),
                    breakdowns.get(game_logic::DerivedStatId::MainhandDamageRoll),
                );
            }
            if let Some(offhand) = combatant.sheet.offense.offhand.as_ref() {
                ui.separator();
                ui.label("Offhand");
                derived_stat_line(
                    ui,
                    format!("Weapon speed: {}", offhand.weapon.speed),
                    breakdowns.get(game_logic::DerivedStatId::OffhandWeaponSpeed),
                );
                let offhand_shield_damage = sim::weapon_damage_expression(
                    &combatant, &opponent_combatant, &offhand.weapon, false, true,
                );
                let offhand_damage_expr = sim::weapon_damage_expression(
                    &combatant, &opponent_combatant, &offhand.weapon, false, false,
                );
                derived_stat_line(
                    ui,
                    format!("Weapon shield damage: {}", offhand_shield_damage),
                    breakdowns.get(game_logic::DerivedStatId::OffhandShieldDamage),
                );
                derived_stat_line(
                    ui,
                    format!("Attack roll: {} + {}", game_logic::combat_die_label(&combatant, 20, offhand.weapon.attack_penetrates_early), offhand.attack_bonus),
                    breakdowns.get(game_logic::DerivedStatId::OffhandAttackRoll),
                );
                derived_stat_line(
                    ui,
                    format!(
                        "Damage roll: {} + {} {:+} vs target DR {} (AP {})",
                        offhand_damage_expr,
                        offhand.strength_damage,
                        combatant.sheet.maneuvers.dualwield_offhand_damage_penalty,
                        target_armor_dr,
                        offhand.weapon.armor_penetration
                    ),
                    breakdowns.get(game_logic::DerivedStatId::OffhandDamageRoll),
                );
            }
        }
        PlayerEditorTab::Tools => match *fighter_tool {
            FighterTool::Macros => macro_panel.show(
                ui, player, opponent, weapon_catalog, armor_catalog, shield_catalog,
                npc_presets, talent_catalog,
            ),
            FighterTool::Tactics => render_tactics_editor(
                ui, id_prefix, player, weapon_catalog, armor_catalog, shield_catalog,
                talent_catalog, tactical_draft, tactical_presets, tactical_preset_index,
                tactical_preset_name, tactical_message, tactical_pending_load,
                tactical_confirm_overwrite, tactical_confirm_delete, tactics_locked, tactics_applied,
            ),
            FighterTool::DpsTest => render_dps_test_tool(
                ui, player_names, dps_attacker_idx, dps_defender_idx, dps_iterations,
                dps_duration_seconds, dps_seed, dps_result, dps_sim_duration, run_dps_test,
            ),
            FighterTool::DamagePlot => render_damage_plot_tool(
                ui, id_prefix, damage_plot_iterations, damage_roll_plot, plot_request,
            ),
        },
    });
}

fn render_magic_editor(ui: &mut egui::Ui, id_prefix: &str, player: &mut PlayerConfig) {
    render_magic_editor_with_catalog(ui, id_prefix, player, hackmaster_sim::core::magic::spell_catalog());
}

fn render_magic_editor_with_catalog(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    catalog: &[hackmaster_sim::core::magic::SpellCatalogEntry],
) {
    use hackmaster_sim::core::magic::{AutoCast, Encumbrance, SpellCastAi, SpellEmpowerment};
    game_logic::migrate_legacy_spells(player);
    ui.push_id((id_prefix, "spells"), |ui| {
        ui.heading("Spells");
        ui.label("Add spells, choose their empowerments, and decide when to cast them. EP is ignored.");
        let magic = &mut player.magic;
        magic.use_essence_costs = false;
        magic.auto_cast = AutoCast::SpellPolicies;
        for spell in catalog {
            ui.push_id(&spell.id, |ui| {
                ui.group(|ui| {
                    let learned = magic.knows_spell(&spell.id);
                    ui.horizontal(|ui| {
                        ui.strong(&spell.name);
                        if spell.level > 0 { ui.label(format!("Level {}", spell.level)); }
                        if learned {
                            if ui.small_button("Remove").clicked() { magic.forget_spell(&spell.id); }
                        } else if ui.small_button("Add spell").clicked() {
                            magic.learn_spell(&spell.id);
                        }
                    });
                    ui.label(&spell.description);
                    if !magic.knows_spell(&spell.id) { return; }
                    let mut ai = magic.ai_for(&spell.id);
                    egui::ComboBox::from_id_source("casting_ai").selected_text(ai.label()).show_ui(ui, |ui| {
                        for choice in SpellCastAi::ALL {
                            ui.selectable_value(&mut ai, choice, choice.label());
                        }
                    });
                    magic.spell_ai.insert(spell.id.clone(), ai);
                    ui.small(spell.casting_help.for_mode(ai));
                    ui.separator();
                    ui.label("Empowerments");
                    ui.small(&spell.casting_description);
                    for empowerment in &spell.empowerments {
                        match empowerment {
                            SpellEmpowerment::Number { field, label, min, max, suffix, .. } => {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    ui.add(egui::DragValue::new(field.value_mut(magic))
                                        .clamp_range(*min..=*max).suffix(suffix));
                                });
                            }
                            SpellEmpowerment::Toggle { field, label } => {
                                ui.checkbox(field.value_mut(magic), label);
                            }
                        }
                    }
                    match game_logic::spell_editor_summary(spell, magic) {
                        Ok(summary) => { ui.small(summary); }
                        Err(error) => { ui.colored_label(egui::Color32::YELLOW, error.to_string()); }
                    }
                });
            });
        }
        ui.collapsing("Casting conditions", |ui| {
            ui.horizontal(|ui| {
                ui.label("Body weight for Repel (0 = 200 lb)");
                ui.add(egui::DragValue::new(&mut magic.body_weight_lbs).clamp_range(0..=100000).suffix(" lb"));
            });
            egui::ComboBox::from_id_source("encumbrance").selected_text(format!("Encumbrance: {:?}", magic.encumbrance)).show_ui(ui, |ui| {
                for value in [Encumbrance::None, Encumbrance::Light, Encumbrance::Moderate, Encumbrance::Heavy] {
                    ui.selectable_value(&mut magic.encumbrance, value, format!("{value:?}"));
                }
            });
            ui.checkbox(&mut magic.arms_restricted, "Arms restricted (blocks somatic components)");
            ui.checkbox(&mut magic.silenced, "Unable to speak (blocks verbal components)");
        });
    });
}

fn render_damage_plot_tool(
    ui: &mut egui::Ui,
    id_prefix: &str,
    damage_plot_iterations: &mut String,
    damage_roll_plot: &mut Option<DamageRollPlotData>,
    plot_request: &mut Option<usize>,
) {
    ui.horizontal(|ui| {
        let iterations = parse_damage_plot_iterations(damage_plot_iterations);
        let plot_enabled = iterations.is_some();
        if ui
            .add_enabled(
                plot_enabled,
                egui::Button::new("Plot damage rolls"),
            ).on_hover_text("Damage before opponent DR")
            .clicked()
        {
            if let Some(iterations) = iterations {
                let iterations = iterations.clamp(1, MAX_DAMAGE_PLOT_ITERATIONS);
                *plot_request = Some(iterations.clamp(1, MAX_DAMAGE_PLOT_ITERATIONS));
            }
        }
        ui.label("Iterations");
        ui.add(
            egui::TextEdit::singleline(damage_plot_iterations)
                .id_source(format!("{id_prefix}_damage_plot_iterations"))
                .desired_width(90.0),
        );
    });

    match parse_damage_plot_iterations(damage_plot_iterations) {
        Some(iterations) if iterations > MAX_DAMAGE_PLOT_ITERATIONS => {
            ui.small(format!(
                "Iterations will be capped at {}.",
                MAX_DAMAGE_PLOT_ITERATIONS
            ));
        }
        None => {
            ui.small("Enter a positive whole number of iterations.");
        }
        Some(_) => {}
    }

    ui.separator();
    if let Some(plot) = damage_roll_plot {
        show_damage_roll_plot(ui, &format!("{id_prefix}_damage_roll_plot"), plot);
    } else {
        ui.label("No damage roll plot yet.");
    }
}

fn parse_damage_plot_iterations(input: &str) -> Option<usize> {
    let cleaned = input
        .chars()
        .filter(|ch| *ch != ',' && *ch != '_')
        .collect::<String>();
    let value = cleaned.trim().parse::<usize>().ok()?;
    (value > 0).then_some(value)
}

fn show_damage_roll_plot(ui: &mut egui::Ui, plot_id: &str, plot: &DamageRollPlotData) {
    ui.heading(format!("Damage Rolls ({} iterations)", plot.iterations));
    if plot.lines.is_empty() {
        ui.label("No damage profiles available.");
        return;
    }

    let x_max = plot.x_max as f64 + 2.0;
    let y_view = (plot.y_max * 1.2).max(0.05);
    let y_floor = -y_view * 0.12;
    let mut hovered_damage = None;
    let mut hovered_values = Vec::new();

    let response = Plot::new(plot_id)
        .legend(Legend::default())
        .include_x(-1.0)
        .include_x(x_max)
        .include_y(y_floor)
        .include_y(y_view)
        .view_aspect(16.0 / 9.0)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .x_grid_spacer(integer_grid_marks)
        .x_axis_label("Damage roll")
        .y_axis_label("Frequency")
        .x_axis_formatter(|mark, _, _| format!("{:.0}", mark.value))
        .show(ui, |plot_space| {
            let pointer = plot_space.pointer_coordinate();
            let snapped = if plot_space.response().hovered() {
                pointer.map(|pos| pos.x.round().clamp(0.0, plot.x_max as f64))
            } else {
                None
            };

            plot_space.hline(HLine::new(0.0).color(Color32::LIGHT_GRAY));
            let tick_step = damage_axis_tick_step(plot.x_max);
            let tick_label_y = y_floor * 0.45;
            for damage in (0..=plot.x_max).step_by(tick_step) {
                plot_space.vline(VLine::new(damage as f64).color(Color32::from_gray(60)));
                plot_space.text(
                    Text::new(
                        PlotPoint::new(damage as f64, tick_label_y),
                        damage.to_string(),
                    )
                    .color(Color32::from_gray(210))
                    .anchor(egui::Align2::CENTER_CENTER),
                );
            }
            if plot.x_max % tick_step != 0 {
                plot_space.vline(VLine::new(plot.x_max as f64).color(Color32::from_gray(60)));
                plot_space.text(
                    Text::new(
                        PlotPoint::new(plot.x_max as f64, tick_label_y),
                        plot.x_max.to_string(),
                    )
                    .color(Color32::from_gray(210))
                    .anchor(egui::Align2::CENTER_CENTER),
                );
            }

            for line in &plot.lines {
                let points = PlotPoints::from_iter(line.points.iter().copied());
                plot_space.line(
                    Line::new(points)
                        .name(line.name.clone())
                        .color(line.color)
                        .highlight(true),
                );
            }

            if let Some(snapped_x) = snapped {
                plot_space.vline(VLine::new(snapped_x).color(Color32::LIGHT_GRAY));
                for line in &plot.lines {
                    if let Some(&value) = line.values.get(snapped_x as usize) {
                        plot_space.points(
                            Points::new(vec![[snapped_x, value]])
                                .radius(4.0)
                                .color(line.color)
                                .name(line.name.clone()),
                        );
                    }
                }
            }

            snapped
        });

    if let Some(damage) = response.inner {
        let damage_idx = damage as usize;
        hovered_damage = Some(damage_idx);
        for line in &plot.lines {
            if let Some(&frequency) = line.values.get(damage_idx) {
                hovered_values.push((line.color, line.name.as_str(), frequency));
            }
        }
    }

    ui.horizontal_wrapped(|ui| {
        for line in &plot.lines {
            ui.colored_label(line.color, format!("{} avg {:.2}", line.name, line.average));
        }
    });

    if let Some(damage) = hovered_damage {
        ui.label(format!("Damage {damage}"));
        for (color, name, frequency) in hovered_values {
            ui.colored_label(color, format!("{name}: {:.2}%", frequency * 100.0));
        }
    } else {
        ui.label("Hover inside the chart to inspect a damage result.");
    }
}

fn damage_axis_tick_step(x_max: usize) -> usize {
    if x_max <= 24 {
        1
    } else {
        x_max.div_ceil(12).max(1)
    }
}

fn integer_grid_marks(input: GridInput) -> Vec<GridMark> {
    let min = input.bounds.0.floor() as i32;
    let max = input.bounds.1.ceil() as i32;
    (min..=max)
        .map(|value| GridMark {
            value: value as f64,
            step_size: 1.0,
        })
        .collect()
}

fn apply_fighter_preset(
    player: &mut PlayerConfig,
    preset: &FighterPreset,
    weapon_catalog: &WeaponCatalog,
    armor_catalog: &ArmorCatalog,
    shield_catalog: &ShieldCatalog,
    race_catalog: &[RaceSpec],
) {
    let attack = tier_from_label(&preset.progression.attack).unwrap_or(ProgressionTier::I);
    let speed = tier_from_label(&preset.progression.speed).unwrap_or(ProgressionTier::I);
    let initiative = tier_from_label(&preset.progression.initiative).unwrap_or(ProgressionTier::I);
    let health = tier_from_label(&preset.progression.health).unwrap_or(ProgressionTier::I);
    player.name = preset.name.clone();
    player.level = preset.level;
    player.progression = Progression::new(attack, speed, initiative, health);
    player.progression.initiative_die = preset.progression.initiative_die;
    player.npc_mode = None;
    player.weapon_masteries = game_logic::weapon_masteries_for_preset(preset, weapon_catalog);
    player.base_hp = preset.base_hp;
    player.move_speed = preset.move_speed;
    player.strength_base = preset.strength_base;
    player.strength_pct = preset.strength_pct;
    player.dex_base = preset.dex_base;
    player.dex_pct = preset.dex_pct;
    player.intelligence = preset.intelligence;
    player.intelligence_pct = preset.intelligence_pct;
    player.wisdom = preset.wisdom;
    player.wisdom_pct = preset.wisdom_pct;
    player.constitution = preset.constitution;
    player.constitution_pct = preset.constitution_pct;
    player.looks = preset.looks;
    player.looks_pct = preset.looks_pct;
    player.charisma = preset.charisma;
    player.charisma_pct = preset.charisma_pct;
    player.ranged_weapon_setup = preset.ranged_weapon_setup.clone();
    player.iron_weapon = preset.iron_weapon;
    player.offhand_iron_weapon = preset.offhand_iron_weapon;
    player.racial_talents = preset.racial_talents;
    player.nearhuman_biped = preset.nearhuman_biped;
    player.masterwork = preset.masterwork.clone();
    player.weapon_material_tier = preset.weapon_material_tier;
    player.offhand_weapon_material_tier = preset.offhand_weapon_material_tier;
    player.armor_material_tier = preset.armor_material_tier;
    player.projectile_material_tier = preset.projectile_material_tier;
    player.offhand_projectile_material_tier = preset.offhand_projectile_material_tier;
    player.shield_material_tier = preset.shield_material_tier;
    player.two_hand_grip = preset.two_hand_grip;
    player.one_path_piercing = preset.one_path_piercing;
    player.decline_pursuit = preset.decline_pursuit;
    let maneuvers = preset.maneuvers;
    player.use_jab = maneuvers.use_jab;
    player.hold_at_bay = maneuvers.hold_at_bay;
    player.called_shot = maneuvers.called_shot;
    player.ranged_styles = maneuvers.ranged_styles;
    player.impaler_direction = maneuvers.impaler_direction;
    player.power_attack = maneuvers.power_attack;
    player.aggressive_attack = maneuvers.aggressive_attack;
    player.charge = maneuvers.charge;
    player.ready_against_charge = maneuvers.ready_against_charge;
    player.tactical_move = maneuvers.tactical_move;
    player.fight_defensively = maneuvers.fight_defensively;
    player.fight_defensively_penalty = maneuvers.fight_defensively_penalty;
    player.full_parry = maneuvers.full_parry;
    player.give_ground = maneuvers.give_ground;
    player.scamper_back = maneuvers.scamper_back;
    player.fighting_withdrawal = maneuvers.fighting_withdrawal;
    player.flee = maneuvers.flee;
    player.mounted = maneuvers.mounted;
    player.mounted_combat = maneuvers.mounted_combat;
    player.defensive_dualwielding = preset.defensive_dualwielding;
    player.offensive_dualwielding = preset.offensive_dualwielding;
    player.environment = game_logic::EnvironmentConfig::default();
    player.misc_modifiers = game_logic::MiscRollModifiers::default();
    player.proficiencies = preset.proficiencies.clone();
    player.talents = preset.talents.clone();
    player.magic = preset.magic.clone();
    player.tactical_policy = preset.tactical_policy.clone();
    game_logic::migrate_legacy_spells(player);
    player.default_weapon_style_ids = preset.default_weapon_style_ids.clone();
    player.weapon_id = find_weapon_id_by_name(weapon_catalog, &preset.weapon)
        .or_else(|| weapon_catalog.first_id())
        .unwrap_or(WeaponId::new(0));
    player.offhand_weapon_id = preset
        .offhand_weapon
        .as_deref()
        .and_then(|name| find_weapon_id_by_name(weapon_catalog, name));
    player.armor_id = find_armor_id_by_name(armor_catalog, &preset.armor)
        .or_else(|| armor_catalog.first_id())
        .unwrap_or(ArmorId::new(0));
    player.shield_id = find_shield_id_by_name(shield_catalog, &preset.shield)
        .or_else(|| shield_catalog.first_id())
        .unwrap_or(ShieldId::new(0));
    player.race_id = preset.race_id.clone();
    // Presets store the displayed, race-adjusted scores.
    player.race_applied = player.race_id.is_some();
    player.race_score_overflow = preset.race_score_overflow;
    player.knockback_step =
        game_logic::knockback_step_for_race_id(player.race_id.as_deref(), race_catalog);
    if let Some(weapon) = weapon_catalog.get(player.weapon_id) {
        game_logic::sanitize_projectile_tier(player, weapon);
    }
}

fn preset_name_belongs_to_other_fighter(player: &PlayerConfig, presets: &FighterPresetCatalog) -> bool {
    presets.entries().iter().enumerate().any(|(index, preset)| {
        preset.name.eq_ignore_ascii_case(player.name.trim())
            && presets.id_from_index(index) != player.fighter_preset
    })
}

/// Commit the preset list and selection only after persistence succeeds.
fn save_fighter_preset_with(
    presets: &mut FighterPresetCatalog,
    selected: &mut Option<FighterPresetId>,
    preset: FighterPreset,
    persist: impl FnOnce(&FighterPresetCatalog) -> Result<(), String>,
) -> Result<(), String> {
    let mut candidate = presets.clone();
    let existing = candidate.entries().iter()
        .position(|entry| entry.name.eq_ignore_ascii_case(&preset.name));
    let id = if let Some(index) = existing {
        let id = candidate.id_from_index(index).expect("Existing preset has an ID");
        candidate.replace(id, preset);
        id
    } else {
        candidate.push(preset)
    };
    persist(&candidate)?;
    *presets = candidate;
    *selected = Some(id);
    Ok(())
}

fn reset_player_to_blank_slate(
    player: &mut PlayerConfig,
    weapon_catalog: &WeaponCatalog,
    armor_catalog: &ArmorCatalog,
    shield_catalog: &ShieldCatalog,
) {
    let fist = find_weapon_id_by_name(weapon_catalog, "Fist")
        .or_else(|| weapon_catalog.first_id())
        .unwrap_or(WeaponId::new(0));
    let mut blank = PlayerConfig::new("New Fighter", fist);
    if let Some(id) = find_armor_id_by_name(armor_catalog, "None") {
        blank.armor_id = id;
    }
    if let Some(id) = find_shield_id_by_name(shield_catalog, "None") {
        blank.shield_id = id;
    }
    *player = blank;
}

fn fighter_preset_from_player(
    player: &PlayerConfig,
    weapon_catalog: &WeaponCatalog,
    armor_catalog: &ArmorCatalog,
    shield_catalog: &ShieldCatalog,
    name: &str,
) -> FighterPreset {
    let weapon = weapon_catalog
        .get(player.weapon_id)
        .map(|weapon| weapon.name.clone())
        .unwrap_or_else(|| "Fist".to_string());
    let armor = armor_catalog
        .get(player.armor_id)
        .and_then(|entry| entry.armor.as_ref().map(|armor| armor.name.clone()))
        .unwrap_or_else(|| "None".to_string());
    let shield = shield_catalog
        .get(player.shield_id)
        .and_then(|entry| entry.shield.as_ref().map(|shield| shield.name.clone()))
        .unwrap_or_else(|| "None".to_string());
    let offhand_weapon = player
        .offhand_weapon_id
        .and_then(|id| weapon_catalog.get(id))
        .map(|weapon| weapon.name.clone());
    FighterPreset {
        tactical_policy: player.tactical_policy.clone(),
        magic: player.magic.clone(),
        name: name.to_string(),
        level: player.level,
        progression: FighterProgression {
            attack: tier_label(player.progression.attack).to_string(),
            speed: tier_label(player.progression.speed).to_string(),
            initiative: tier_label(player.progression.initiative).to_string(),
            initiative_die: player.progression.initiative_die,
            health: tier_label(player.progression.health).to_string(),
        },
        masteries: FighterMasteries::default(),
        weapon_masteries: Some(
            player
                .weapon_masteries
                .iter()
                .map(|(&group, &points)| {
                    (group, game_logic::normalized_group_mastery(group, points))
                })
                .collect(),
        ),
        base_hp: player.base_hp,
        move_speed: player.move_speed,
        strength_base: player.strength_base,
        strength_pct: player.strength_pct,
        dex_base: player.dex_base,
        dex_pct: player.dex_pct,
        intelligence: player.intelligence,
        intelligence_pct: player.intelligence_pct,
        wisdom: player.wisdom,
        wisdom_pct: player.wisdom_pct,
        constitution: player.constitution,
        constitution_pct: player.constitution_pct,
        looks: player.looks,
        looks_pct: player.looks_pct,
        charisma: player.charisma,
        charisma_pct: player.charisma_pct,
        weapon,
        offhand_weapon,
        armor,
        shield,
        ranged_weapon_setup: player.ranged_weapon_setup.clone(),
        iron_weapon: player.iron_weapon,
        offhand_iron_weapon: player.offhand_iron_weapon,
        racial_talents: player.racial_talents,
        nearhuman_biped: player.nearhuman_biped,
        masterwork: player.masterwork.clone(),
        weapon_material_tier: player.weapon_material_tier,
        offhand_weapon_material_tier: player.offhand_weapon_material_tier,
        armor_material_tier: player.armor_material_tier,
        projectile_material_tier: player.projectile_material_tier,
        offhand_projectile_material_tier: player.offhand_projectile_material_tier,
        shield_material_tier: player.shield_material_tier,
        two_hand_grip: player.two_hand_grip,
        one_path_piercing: player.one_path_piercing,
        decline_pursuit: player.decline_pursuit,
        maneuvers: game_logic::CombatManeuverConfig {
            ranged_styles: player.ranged_styles,
            impaler_direction: player.impaler_direction,
            use_jab: player.use_jab,
            hold_at_bay: player.hold_at_bay,
            called_shot: player.called_shot,
            power_attack: player.power_attack,
            aggressive_attack: player.aggressive_attack,
            charge: player.charge,
            ready_against_charge: player.ready_against_charge,
            tactical_move: player.tactical_move,
            fight_defensively: player.fight_defensively,
            fight_defensively_penalty: game_logic::normalize_fight_defensively_penalty(
                player.fight_defensively_penalty,
            ),
            full_parry: player.full_parry,
            give_ground: player.give_ground,
            scamper_back: player.scamper_back,
            fighting_withdrawal: player.fighting_withdrawal,
            flee: player.flee,
            mounted: player.mounted,
            mounted_combat: player.mounted_combat,
        },
        defensive_dualwielding: player.defensive_dualwielding,
        offensive_dualwielding: player.offensive_dualwielding,
        race_id: player.race_id.clone(),
        race_score_overflow: player.race_score_overflow,
        proficiencies: player.proficiencies.clone(),
        talents: player.talents.clone(),
        default_weapon_style_ids: player.default_weapon_style_ids.clone(),
    }
}

fn tier_from_label(label: &str) -> Option<ProgressionTier> {
    match label.trim() {
        "I" | "1" => Some(ProgressionTier::I),
        "II" | "2" => Some(ProgressionTier::II),
        "III" | "3" => Some(ProgressionTier::III),
        "IV" | "4" => Some(ProgressionTier::IV),
        "V" | "5" => Some(ProgressionTier::V),
        "VI" | "6" => Some(ProgressionTier::VI),
        _ => None,
    }
}

fn find_weapon_id_by_name(catalog: &WeaponCatalog, name: &str) -> Option<WeaponId> {
    catalog
        .entries()
        .iter()
        .position(|weapon| weapon.name.eq_ignore_ascii_case(name))
        .and_then(|idx| catalog.id_from_index(idx))
}

fn find_armor_id_by_name(catalog: &ArmorCatalog, name: &str) -> Option<ArmorId> {
    if name.eq_ignore_ascii_case("None") {
        return catalog.first_id();
    }
    catalog
        .entries()
        .iter()
        .position(|entry| {
            entry
                .armor
                .as_ref()
                .map(|armor| armor.name.eq_ignore_ascii_case(name))
                .unwrap_or(false)
        })
        .and_then(|idx| catalog.id_from_index(idx))
}

fn find_shield_id_by_name(catalog: &ShieldCatalog, name: &str) -> Option<ShieldId> {
    if name.eq_ignore_ascii_case("None") {
        return catalog.first_id();
    }
    catalog
        .entries()
        .iter()
        .position(|entry| {
            entry
                .shield
                .as_ref()
                .map(|shield| shield.name.eq_ignore_ascii_case(name))
                .unwrap_or(false)
        })
        .and_then(|idx| catalog.id_from_index(idx))
}

fn render_race_selector(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    races: &[RaceSpec],
    talents: &TalentCatalog,
) {
    let current = race_for_player(player, races);
    let notice_id = egui::Id::new((id_prefix, "race_change_notice"));
    ui.add_enabled_ui(player.npc_preset.is_none(), |ui| {
        // Older cloud sheets used the same flag for unapplied choices and for
        // already-adjusted presets. Let the owner resolve that once on edit.
        let legacy = current.filter(|_| !player.race_applied);
        let legacy_key = notice_id.with((&player.name, &player.race_id, "legacy_scores"));
        let mut scores_include_race = ui.data(|d| d.get_temp::<bool>(legacy_key)).unwrap_or(true);
        if let Some(race) = legacy {
            let label = format!("Current scores already include {} modifiers", race.name);
            if ui.checkbox(&mut scores_include_race, label).changed() {
                ui.data_mut(|d| d.insert_temp(legacy_key, scores_include_race));
            }
        }
        let mut selection = races.iter().position(|r| Some(r.id.as_str()) == player.race_id.as_deref());
        let selector_id = (id_prefix, "race");
        let changed = ui.horizontal(|ui| {
            ui.label("Race").on_hover_text(
                "Changing race updates ability scores, base HP and knockback, and removes ineligible talents."
            );
            searchable_select(
                ui, selector_id,
                current.map_or("None", |r| r.name.as_str()), &mut selection,
                std::iter::once((None, "None".to_string(), true))
                    .chain(races.iter().enumerate().map(|(i, r)| (Some(i), r.name.clone(), true))),
            )
        }).inner;
        if changed {
            hackmaster_sim::ui_widgets::clear_select_search(ui, selector_id);
            if legacy.is_some() {
                player.race_applied = scores_include_race;
                ui.data_mut(|d| d.remove::<bool>(legacy_key));
            }
            let next = selection.map(|i| &races[i]);
            let removed = game_logic::change_player_race(player, races, next, talents);
            let message = (!removed.is_empty()).then(|| format!("Removed talents: {}", removed.join(", ")));
            ui.data_mut(|d| d.insert_temp(notice_id, (player.name.clone(), player.race_id.clone(), message)));
        }
        if let Some((name, race_id, Some(message))) = ui.data(|d|
            d.get_temp::<(String, Option<String>, Option<String>)>(notice_id)
        ) {
            if name == player.name && race_id == player.race_id {
                ui.label(message);
            }
        }
    });
}

fn race_adjustment_summary(race: &RaceSpec) -> String {
    let mut parts = Vec::new();
    let adj = &race.ability_adjustments;
    if adj.strength != 0 {
        parts.push(format!("STR {:+}", adj.strength));
    }
    if adj.dexterity != 0 {
        parts.push(format!("DEX {:+}", adj.dexterity));
    }
    if adj.intelligence != 0 {
        parts.push(format!("INT {:+}", adj.intelligence));
    }
    if adj.wisdom != 0 {
        parts.push(format!("WIS {:+}", adj.wisdom));
    }
    if adj.constitution != 0 {
        parts.push(format!("CON {:+}", adj.constitution));
    }
    if adj.looks != 0 {
        parts.push(format!("LKS {:+}", adj.looks));
    }
    if adj.charisma != 0 {
        parts.push(format!("CHA {:+}", adj.charisma));
    }
    if parts.is_empty() {
        "No stat adjustments".to_string()
    } else {
        parts.join(", ")
    }
}

fn ability_percentile_editor(ui: &mut egui::Ui, label: &str, base: &mut u8, percentile: &mut u8) {
    ui.horizontal(|ui| {
        let name = ui.label(label);
        ui.add(egui::Slider::new(base, 1..=25).step_by(1.0))
            .labelled_by(name.id);
        let fractional = ui.add(
            egui::DragValue::new(percentile)
                .clamp_range(1..=100)
                .speed(1)
                .custom_formatter(|value, _| format!("{:02}", value as u8)),
        );
        ui.ctx().accesskit_node_builder(fractional.id, |node| {
            node.set_name(format!("{label} fractional"));
        });
    });
}

fn npc_ability_controls(ui: &mut egui::Ui, mode: Option<&mut NpcMode>) -> bool {
    // Lay out hidden rows with the same widgets so wrapping and UI scaling match.
    ui.add_visible_ui(mode.is_some(), |ui| {
        let mut placeholder = AbilityChoice::default();
        let mut no_progression = None;
        let (starting, growth) = mode.map(|m| (&mut m.starting, &mut m.separate_progression))
            .unwrap_or((&mut placeholder, &mut no_progression));
        let mut changed = npc_ability_choice(ui, "Abilities archetype", starting);
        let mut separate = growth.is_some();
        if ui.checkbox(&mut separate, "Separate progression")
            .on_hover_text("Choose level gains independently of the starting scores.").changed()
        {
            *growth = separate.then(|| starting.clone());
            changed = true;
        }
        let mut linked = starting.clone();
        changed |= ui.add_visible_ui(separate, |ui| {
            npc_ability_choice(ui, "Progression archetype", growth.as_mut().unwrap_or(&mut linked))
        }).inner;
        changed
    }).inner
}

const NPC_BADGE_SIZE: egui::Vec2 = egui::vec2(30.0, 24.0);

fn npc_ability_choice(ui: &mut egui::Ui, label: &str, choice: &mut AbilityChoice) -> bool {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(NPC_BADGE_SIZE.y));
    let layout = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        let mut changed = npc_choice(ui, label, Some(&mut choice.archetype), ability_archetypes(), Clone::clone);
        changed |= npc_quality_badge(ui, label, &mut choice.quality).changed();
        changed
    }).inner
}

fn npc_quality_badge(
    ui: &mut egui::Ui,
    label: &str,
    quality: &mut AbilityQuality,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(NPC_BADGE_SIZE, egui::Sense::click());
    if response.clicked() {
        *quality = quality.next();
        response.mark_changed();
    }

    let metal = match quality {
        AbilityQuality::Common => Color32::from_gray(170),
        AbilityQuality::Normal => Color32::from_rgb(214, 152, 103),
        AbilityQuality::Elite => Color32::from_rgb(194, 218, 240),
        AbilityQuality::Heroic => Color32::from_rgb(255, 213, 112),
    };
    let center = rect.center();
    let point = |x, y| center + egui::vec2(x, y);
    let shield = vec![
        point(-8.0, -8.0),
        point(8.0, -8.0),
        point(7.0, 2.0),
        point(4.0, 6.0),
        point(0.0, 9.0),
        point(-4.0, 6.0),
        point(-7.0, 2.0),
    ];
    let painter = ui.painter();
    painter.add(egui::Shape::convex_polygon(
        shield,
        Color32::from_rgb(43, 43, 47),
        egui::Stroke::new(if response.hovered() || response.has_focus() { 2.0 } else { 1.3 }, metal),
    ));
    let stroke = egui::Stroke::new(1.7, metal);
    let chevron = |y: f32| {
        painter.add(egui::Shape::line(
            vec![
                point(-4.5, y + 2.0),
                point(0.0, y - 1.0),
                point(4.5, y + 2.0),
            ],
            stroke,
        ));
    };
    match quality {
        AbilityQuality::Common => {}
        AbilityQuality::Normal => chevron(0.0),
        AbilityQuality::Elite => {
            chevron(-3.0);
            chevron(1.5);
        }
        AbilityQuality::Heroic => {
            let crown = vec![
                point(-5.0, -3.5),
                point(-2.5, -1.0),
                point(0.0, -5.0),
                point(2.5, -1.0),
                point(5.0, -3.5),
                point(3.5, 2.0),
                point(-3.5, 2.0),
            ];
            painter.add(egui::Shape::closed_line(crown, stroke));
            painter.line_segment([point(-3.0, 4.3), point(3.0, 4.3)], stroke);
        }
    }

    let hint = format!(
        "{label} quality: {quality:?}. Click for {:?}.",
        quality.next()
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, &hint));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
}

fn npc_choice<T: PartialEq>(
    ui: &mut egui::Ui, label: &str, mut value: Option<&mut T>, options: impl IntoIterator<Item = T>, caption: impl Fn(&T) -> String,
) -> bool {
    ui.add_visible_ui(value.is_some(), |ui| {
        ui.horizontal(|ui| {
            ui.label(label);
            let text = value.as_deref().map(&caption).unwrap_or_default();
            egui::ComboBox::from_id_source(label).selected_text(text).show_ui(ui, |ui| {
                let Some(selected) = value.as_deref_mut() else { return false };
                let mut changed = false;
                for option in options {
                    let text = caption(&option);
                    changed |= ui.selectable_value(selected, option, text).changed();
                }
                changed
            }).inner.unwrap_or(false)
        }).inner
    }).inner
}

fn render_advancements(ui: &mut egui::Ui, id_prefix: &str, progression: &mut Progression) {
    use ProgressionTier::*;
    let tiers = [I, II, III, IV, V, VI];
    ui.label("Advancements");
    for (id, label, tier, choices) in [
        ("attack", "Attack Tier", &mut progression.attack, &tiers[..]),
        ("speed", "Speed Tier", &mut progression.speed, &tiers[..]),
        ("initiative", "Initiative Tier", &mut progression.initiative, &tiers[..5]),
        ("health", "Health Tier", &mut progression.health, &tiers[..5]),
    ] {
        ui.horizontal(|ui| tier_combo(ui, format!("{id_prefix}_{id}_tier"), label, tier, choices));
    }
    ui.add_visible_ui(progression.initiative_die.is_some(), |ui| {
        let mut placeholder = I;
        let die = progression.initiative_die.as_mut().unwrap_or(&mut placeholder);
        ui.horizontal(|ui| tier_combo(ui, format!("{id_prefix}_die_tier"), "Initiative Die Tier", die, &tiers[..5]));
    });
}

fn render_weapon_masteries(ui: &mut egui::Ui, id_prefix: &str, player: &mut PlayerConfig) {
    ui.label("Weapon masteries");
    egui::Grid::new(format!("{id_prefix}_weapon_masteries"))
        .striped(true)
        .spacing(egui::vec2(8.0, 4.0))
        .show(ui, |ui| {
            for label in ["Group", "ATK", "DMG", "SPD", "DEF"] {
                ui.strong(label);
            }
            ui.end_row();
            for group in game_logic::MASTERY_GROUPS {
                ui.label(game_logic::mastery_group_label(group));
                let points = player.mastery_mut(group);
                for aspect in [&mut points.attack, &mut points.damage] {
                    if game_logic::mastery_has_attack_and_damage(group) {
                        ui.add(egui::DragValue::new(aspect).clamp_range(0..=6).prefix("+"));
                    } else {
                        ui.label("—");
                    }
                }
                ui.add(
                    egui::DragValue::new(&mut points.speed)
                        .clamp_range(0..=6)
                        .prefix("−"),
                );
                if game_logic::mastery_has_defense(group) {
                    ui.add(
                        egui::DragValue::new(&mut points.defense)
                            .clamp_range(0..=6)
                            .prefix("+"),
                    );
                } else {
                    ui.label("—");
                }
                ui.end_row();
            }
        });
}

fn format_talent_requirement_failure(
    failure: &game_logic::TalentRequirementFailure,
    talent_catalog: &TalentCatalog,
) -> String {
    match failure {
        game_logic::TalentRequirementFailure::MinAge { required, current } => format!("Requires age {required}+ (current {current})"),
        game_logic::TalentRequirementFailure::AverageArtistryPainting => "Requires Average Artistry (painting)".into(),
        game_logic::TalentRequirementFailure::MinLevel { required, current } => {
            format!("Requires level {required} (current {current}).")
        }
        game_logic::TalentRequirementFailure::MinStatBase {
            stat,
            required,
            current,
        } => format!("Requires {} {required}+ (current {current}).", stat.label()),
        game_logic::TalentRequirementFailure::MinStatPercentile {
            stat,
            required,
            current,
        } => {
            let current_label = current
                .map(|value| value.to_string())
                .unwrap_or_else(|| "N/A".to_string());
            format!(
                "Requires {} percentile {required}+ (current {current_label}).",
                stat.label()
            )
        }
        game_logic::TalentRequirementFailure::RequiresTalent {
            id,
            required_rank,
            current_rank,
        } => {
            let talent_name = talent_catalog
                .entries()
                .iter()
                .find(|talent| talent.id == *id)
                .map(|talent| talent.name.as_str())
                .unwrap_or(id.as_str());
            format!("Requires {talent_name} rank {required_rank} (current {current_rank}).")
        }
        game_logic::TalentRequirementFailure::MissingSizeLLargeSwordProficiency => {
            "Requires proficiency in at least one type of size L large sword.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingShieldProficiency => {
            "Requires shield proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingArmerociPoleProficiency => {
            "Requires proficiency with a large sword or polearm with at least 5 feet of reach."
                .to_string()
        }
        game_logic::TalentRequirementFailure::MissingCrescentMoonProficiency => {
            "Requires proficiency in at least one small sword and one size M large sword."
                .to_string()
        }
        game_logic::TalentRequirementFailure::MissingDoomrazorProficiency => {
            "Requires proficiency in at least one piercing melee weapon.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingFallingSunProficiency => {
            "Requires flamberge or two-handed sword proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingFymblwngerProficiency => {
            "Requires battle axe, executioner's axe, or greataxe proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingHammererProficiency => {
            "Requires greathammer, hammer, maul, or warhammer proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingHobblerProficiency => {
            "Requires proficiency in at least one polearm or spear.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingLargeSpearProficiency => {
            "Requires proficiency in at least one size L spear.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingIthicanPrinceProficiency => {
            "Requires shield proficiency and at least one small sword proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingQuietRiverProficiency => {
            "Requires fist proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingRegenstatProficiency => {
            "Requires proficiency in at least one size M small or large sword.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingReturnerProficiency => {
            "Requires proficiency in at least one size L large sword.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingRhdwngFlowProficiency => {
            "Requires proficiency in at least one throwing weapon.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingRohavalanBridgeProficiency => {
            "Requires staff proficiency or polearm proficiency.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingScornOfTheDissendriProficiency => {
            "Requires proficiency in at least one size S melee weapon.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingSwordReachStyleProficiency => {
            "Requires proficiency in at least one size S or M sword with at least 2 feet of reach."
                .to_string()
        }
        game_logic::TalentRequirementFailure::MissingSixPathsProficiency => {
            "Requires shield proficiency and at least one size M large sword proficiency."
                .to_string()
        }
        game_logic::TalentRequirementFailure::MissingThreeMountainsProficiency => {
            "Requires proficiency in at least one crushing melee weapon.".to_string()
        }
        game_logic::TalentRequirementFailure::MissingNewWeaponStyleProficiency { style } => {
            format!("Missing required weapon proficiency for {style}")
        }
        game_logic::TalentRequirementFailure::MissingUnbreakableWallProficiency => {
            "Requires shield proficiency.".to_string()
        }
    }
}

fn talent_display_label(selection: &TalentSelection, talent_catalog: &TalentCatalog) -> String {
    let talent_name = talent_catalog
        .entries()
        .iter()
        .find(|talent| talent.id == selection.id)
        .map(|talent| talent.name.as_str())
        .unwrap_or(selection.id.as_str());
    let mut details: Vec<String> = Vec::new();
    if let Some(weapon) = selection.weapon.as_ref() {
        details.push(weapon.clone());
    }
    if selection.rank > 1 {
        details.push(format!("rank {}", selection.rank));
    }
    if details.is_empty() {
        talent_name.to_string()
    } else {
        format!("{talent_name} ({})", details.join(", "))
    }
}

fn race_for_player<'a>(
    player: &PlayerConfig,
    race_catalog: &'a [RaceSpec],
) -> Option<&'a RaceSpec> {
    player
        .race_id
        .as_ref()
        .and_then(|id| race_catalog.iter().find(|race| race.id == *id))
}

fn render_talent_selector(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    weapon_catalog: &WeaponCatalog,
    race_catalog: &[RaceSpec],
    talent_catalog: &TalentCatalog,
    filter: &mut TalentFilter,
) {
    if talent_catalog.is_empty() {
        ui.label("No talents loaded.");
        return;
    }

    let active_category = &mut filter.category;
    ui.horizontal(|ui| {
        let label = ui.label("Search talents");
        ui.text_edit_singleline(&mut filter.search).labelled_by(label.id);
    });
    let query = filter.search.trim().to_lowercase();
    let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let active_race = race_for_player(player, race_catalog);
    let mut categories: BTreeMap<&str, Vec<&TalentSpec>> = BTreeMap::new();
    for spec in talent_catalog.entries() {
        if !game_logic::talent_matches_race(spec, active_race) {
            continue;
        }
        let category = if spec.category.trim().is_empty() {
            "Uncategorized"
        } else {
            spec.category.as_str()
        };
        let entries = categories.entry(category).or_default();
        if matches(&spec.name) {
            entries.push(spec);
        }
    }
    categories.entry(TALENT_TAB_RACIALS).or_default();
    let total_count: usize = categories.values().map(Vec::len).sum();
    let mut learned: Vec<_> = player.talents.iter().enumerate()
        .map(|(index, selection)| (talent_display_label(selection, talent_catalog), index))
        .filter(|(label, _)| matches(label))
        .collect();

    if active_category != TALENT_TAB_ALL
        && active_category != TALENT_TAB_LEARNED
        && !categories.contains_key(active_category.as_str())
    {
        active_category.clear();
        active_category.push_str(TALENT_TAB_ALL);
    }

    ui.horizontal_wrapped(|ui| {
        let all_label = format!("{TALENT_TAB_ALL} ({total_count})");
        if ui
            .selectable_label(active_category.as_str() == TALENT_TAB_ALL, all_label)
            .clicked()
        {
            active_category.clear();
            active_category.push_str(TALENT_TAB_ALL);
        }
        let learned_label = format!("{TALENT_TAB_LEARNED} ({})", learned.len());
        if ui
            .selectable_label(
                active_category.as_str() == TALENT_TAB_LEARNED,
                learned_label,
            )
            .clicked()
        {
            active_category.clear();
            active_category.push_str(TALENT_TAB_LEARNED);
        }
        for (category, specs) in &categories {
            let label = format!("{category} ({})", specs.len());
            if ui
                .selectable_label(active_category.as_str() == *category, label)
                .clicked()
            {
                active_category.clear();
                active_category.push_str(category);
            }
        }
    });
    ui.separator();

    let abilities = game_logic::ability_set_from_player(player);
    let talent_snapshot = player.talents.clone();
    let proficiency_snapshot = player.proficiencies.clone();
    let context = game_logic::TalentContext {
        age_years: player.racial_talents.age_years,
        average_artistry_painting: player.racial_talents.average_artistry_painting,
        level: player.level,
        stats: &abilities,
        talents: &talent_snapshot,
        proficiencies: &proficiency_snapshot,
        weapon_catalog: Some(weapon_catalog),
    };
    let mut add_queue: Vec<TalentSelection> = Vec::new();
    let mut remove_queue: Vec<usize> = Vec::new();
    let default_group = weapon_catalog
        .get(player.weapon_id)
        .map(|weapon| weapon_group_label(weapon.group))
        .unwrap_or(WEAPON_GROUP_LABELS[0]);

    if active_category.as_str() == TALENT_TAB_LEARNED {
        if learned.is_empty() {
            ui.label(if query.is_empty() { "No learned talents." } else { "No matching talents." });
        }
        learned.sort_by(|left, right| left.0.cmp(&right.0));
        for (label, index) in learned {
            ui.horizontal(|ui| {
                if ui.button("Remove").clicked() {
                    remove_queue.push(index);
                }
                ui.label(label);
            });
        }
    } else {
        let show_all = active_category.as_str() == TALENT_TAB_ALL;
        let mut any_match = false;
        for (category, specs) in categories {
            if specs.is_empty() || (!show_all && active_category.as_str() != category) {
                continue;
            }
            any_match = true;
            if show_all {
                ui.separator();
                ui.label(category);
            }
            for spec in specs {
                render_talent_entry(
                    ui,
                    id_prefix,
                    player,
                    default_group,
                    weapon_catalog,
                    talent_catalog,
                    spec,
                    &context,
                    &mut add_queue,
                    &mut remove_queue,
                );
            }
        }
        if !any_match {
            let message = if query.is_empty() && active_category.as_str() == TALENT_TAB_RACIALS {
                if active_race.is_some() {
                    "No racial talents available for the selected race."
                } else {
                    "Select a race in Core to view racial talents."
                }
            } else {
                "No matching talents."
            };
            ui.label(message);
        }
    }

    if !add_queue.is_empty() {
        player.talents.extend(add_queue);
    }

    if !remove_queue.is_empty() {
        remove_queue.sort_unstable();
        remove_queue.dedup();
        for index in remove_queue.into_iter().rev() {
            if index < player.talents.len() {
                player.talents.remove(index);
            }
        }
    }
}

fn render_talent_entry(
    ui: &mut egui::Ui,
    id_prefix: &str,
    player: &mut PlayerConfig,
    default_group: &str,
    weapon_catalog: &WeaponCatalog,
    talent_catalog: &TalentCatalog,
    spec: &TalentSpec,
    context: &game_logic::TalentContext<'_>,
    add_queue: &mut Vec<TalentSelection>,
    remove_queue: &mut Vec<usize>,
) {
    let selected_index = player.talents.iter().position(|sel| sel.id == spec.id);
    let requirement_failures = game_logic::evaluate_talent_requirements(spec, context);
    let locked = !requirement_failures.is_empty();
    let is_nyi = !game_logic::talent_is_implemented(spec);
    // Keep prerequisite purchases available even when their own effect is NYI.
    let is_runtime_prerequisite = is_nyi && talent_catalog.entries().iter().any(|talent| {
        game_logic::talent_is_implemented(talent) && talent.requirements.iter().any(|requirement| {
            matches!(requirement, hackmaster_sim::core::types::TalentRequirement::RequiresTalent { id, .. } if id == &spec.id)
        })
    });
    let requires_group = game_logic::talent_requires_weapon_group(spec);
    let muted_color = ui.visuals().weak_text_color();
    let selectable = !is_nyi || requires_group || is_runtime_prerequisite;
    let can_adjust = !locked && selectable;
    let allow_add = !locked && selectable;
    let allow_force_add = locked && selectable;
    ui.group(|ui| {
        ui.horizontal(|ui| {
            if is_nyi {
                ui.colored_label(muted_color, spec.name.as_str());
            } else {
                ui.label(spec.name.as_str());
            }
            if let Some(index) = selected_index {
                if selectable && requirement_failures.iter().any(|failure| {
                    matches!(failure, game_logic::TalentRequirementFailure::MinLevel { .. })
                }) && ui.button("Override level").clicked() {
                    player.talents[index].ignore_level_requirement = true;
                }
                if ui.button("Remove").clicked() {
                    remove_queue.push(index);
                }
            } else {
                let add_clicked = ui
                    .add_enabled(allow_add, egui::Button::new("Add"))
                    .clicked();
                let force_add_clicked = if locked {
                    ui.add_enabled(allow_force_add, egui::Button::new("Force add"))
                        .clicked()
                } else {
                    false
                };
                if add_clicked || force_add_clicked {
                    let weapon = if requires_group {
                        Some(default_group.to_string())
                    } else if game_logic::talent_requires_weapon(spec) {
                        weapon_catalog
                            .get(player.weapon_id)
                            .map(|weapon| weapon.name.clone())
                            .or_else(|| {
                                weapon_catalog
                                    .entries()
                                    .first()
                                    .map(|weapon| weapon.name.clone())
                            })
                    } else {
                        None
                    };
                    add_queue.push(TalentSelection {
                        ignore_level_requirement: force_add_clicked,
                        id: spec.id.clone(),
                        rank: 1,
                        weapon,
                    });
                }
            }
        });
        if let Some(cost) = spec.cost_bp {
            let text = format!("Cost: {cost} BP");
            if is_nyi {
                ui.colored_label(muted_color, text);
            } else {
                ui.label(text);
            }
        }
        if let Some(cost) = spec.cost_lp {
            let text = format!("Cost: {cost} LP");
            if is_nyi {
                ui.colored_label(muted_color, text);
            } else {
                ui.label(text);
            }
        }
        if let Some(cost) = spec.cost_rp {
            let text = format!("Cost: {cost} RP");
            if is_nyi {
                ui.colored_label(muted_color, text);
            } else {
                ui.label(text);
            }
        }
        if is_nyi {
            ui.colored_label(muted_color, "NYI");
            if is_runtime_prerequisite {
                ui.label("Available as a prerequisite; its own effect is not simulated.");
            }
        } else {
            ui.label(spec.description.as_str());
            if spec.id == "ideal_self" {
                let bonus = sim::IdealSelfBonuses::for_level(player.level);
                ui.label(format!("Level {} at full HP: Damage {:+}, Feat of Strength {:+}, DR {:+}",
                    player.level, bonus.damage, bonus.feat_of_strength, bonus.damage_reduction));
            }
        }
        if locked && (!is_nyi || is_runtime_prerequisite) {
            ui.colored_label(Color32::from_rgb(180, 70, 70), "Requirements not met:");
            for failure in &requirement_failures {
                ui.label(format!(
                    "- {}",
                    format_talent_requirement_failure(failure, talent_catalog)
                ));
            }
        }
        if let Some(index) = selected_index {
            let selection = &mut player.talents[index];
            let max_rank = spec.max_rank.max(1);
            if selection.rank == 0 || selection.rank > max_rank {
                selection.rank = selection.rank.clamp(1, max_rank);
            }
            if max_rank > 1 {
                ui.add_enabled(
                    can_adjust,
                    egui::Slider::new(&mut selection.rank, 1..=max_rank)
                        .step_by(1.0)
                        .text("Rank"),
                );
            } else {
                selection.rank = 1;
                if is_nyi {
                    ui.colored_label(muted_color, "Rank: 1");
                } else {
                    ui.label("Rank: 1");
                }
            }

            if requires_group {
                if selection.weapon.is_none()
                    || !WEAPON_GROUP_LABELS
                        .iter()
                        .any(|label| Some(*label) == selection.weapon.as_deref())
                {
                    selection.weapon = Some(default_group.to_string());
                }
                let selected_text = selection
                    .weapon
                    .clone()
                    .unwrap_or_else(|| "Select group".to_string());
                ui.horizontal(|ui| {
                    if is_nyi {
                        ui.colored_label(muted_color, "Group");
                    } else {
                        ui.label("Group");
                    }
                    ui.add_enabled_ui(can_adjust, |ui| {
                        searchable_select(
                            ui,
                            format!("{id_prefix}_talent_group_{}", spec.id),
                            selected_text,
                            &mut selection.weapon,
                            WEAPON_GROUP_LABELS
                                .into_iter()
                                .map(|label| (Some(label.to_string()), label.to_string(), true)),
                        );
                    });
                });
            } else if game_logic::talent_requires_weapon(spec) {
                if selection.weapon.is_none() {
                    selection.weapon = weapon_catalog
                        .get(player.weapon_id)
                        .map(|weapon| weapon.name.clone())
                        .or_else(|| {
                            weapon_catalog
                                .entries()
                                .first()
                                .map(|weapon| weapon.name.clone())
                        });
                }
                let selected_text = selection
                    .weapon
                    .clone()
                    .unwrap_or_else(|| "Select weapon".to_string());
                ui.horizontal(|ui| {
                    if is_nyi {
                        ui.colored_label(muted_color, "Weapon");
                    } else {
                        ui.label("Weapon");
                    }
                    ui.add_enabled_ui(can_adjust, |ui| {
                        searchable_select(
                            ui,
                            format!("{id_prefix}_talent_weapon_{}", spec.id),
                            selected_text,
                            &mut selection.weapon,
                            weapon_catalog.entries().iter().map(|weapon| {
                                (Some(weapon.name.clone()), weapon.name.clone(), true)
                            }),
                        );
                    });
                });
            }
        }
    });
}

fn tier_label(tier: ProgressionTier) -> &'static str {
    match tier {
        ProgressionTier::I => "I",
        ProgressionTier::II => "II",
        ProgressionTier::III => "III",
        ProgressionTier::IV => "IV",
        ProgressionTier::V => "V",
        ProgressionTier::VI => "VI",
    }
}

fn tier_combo(
    ui: &mut egui::Ui,
    id_source: String,
    label: &str,
    selection: &mut ProgressionTier,
    tiers: &[ProgressionTier],
) {
    ui.label(label);
    let mut value = *selection;
    searchable_select(
        ui,
        id_source,
        tier_label(*selection),
        &mut value,
        tiers
            .iter()
            .map(|tier| (*tier, tier_label(*tier).to_string(), true)),
    );
    *selection = value;
}

fn material_tier_combo(ui: &mut egui::Ui, id_source: String, label: &str, selection: &mut i32) {
    ui.label(label);
    searchable_select(
        ui,
        id_source,
        format!("+{selection}"),
        selection,
        (0..=5).map(|tier| (tier, format!("+{tier}"), true)),
    );
}

fn armor_display_name(entry: Option<&ArmorEntry>) -> String {
    entry
        .map(|armor| armor.label.clone())
        .unwrap_or_else(|| "None".to_string())
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    hackmaster_sim::console::maybe_enable_console();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([980.0, 560.0])
        .with_min_inner_size([640.0, 360.0]);
    if let Some(icon) = hackmaster_sim::assets::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "HackMaster Simulator",
        options,
        Box::new(|_cc| Box::new(SimGuiApp::new())),
    )
}

#[cfg(test)]
#[path = "sim_gui/smoke_tests.rs"]
mod smoke_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn blank_slate_reset_clears_character_data_and_uses_fists() {
        let mut app = app_fixture();
        let player = &mut app.players[0];
        player.name = "Preset Fighter".into();
        player.level = 8;
        player.strength_base = 18;
        player.dex_base = 17;
        player.intelligence = 16;
        player.magic.known_spells.push("echo_strike".into());
        player.proficiencies.push("Old proficiency".into());
        player.talents.push(TalentSelection {
            ignore_level_requirement: false,
            id: "old_talent".into(),
            rank: 1,
            weapon: None,
        });
        player.race_id = Some("old_race".into());
        player.fighter_preset = Some(game_logic::FighterPresetId::new(1));
        player.npc_preset = Some(game_logic::NpcPresetId::new(1));

        reset_player_to_blank_slate(
            player,
            &app.weapon_catalog,
            &app.armor_catalog,
            &app.shield_catalog,
        );

        let player = &app.players[0];
        assert_eq!(player.name, "New Fighter");
        assert_eq!(player.level, 1);
        assert_eq!(
            [
                player.strength_base,
                player.dex_base,
                player.intelligence,
                player.wisdom,
                player.constitution,
                player.looks,
                player.charisma,
            ],
            [10; 7]
        );
        assert_eq!(
            app.weapon_catalog.get(player.weapon_id).unwrap().name,
            "Fist"
        );
        assert!(app
            .armor_catalog
            .get(player.armor_id)
            .unwrap()
            .armor
            .is_none());
        assert!(app
            .shield_catalog
            .get(player.shield_id)
            .unwrap()
            .shield
            .is_none());
        assert_eq!(player.offhand_weapon_id, None);
        assert_eq!(player.fighter_preset, None);
        assert_eq!(player.npc_preset, None);
        assert_eq!(player.race_id, None);
        assert!(player.magic.known_spells.is_empty());
        assert!(player.proficiencies.is_empty());
        assert!(player.talents.is_empty());
        assert!(player.tactical_policy.is_default());
    }

    #[test]
    fn ego_cache_reuses_unchanged_results_and_invalidates_each_input() {
        use std::sync::Arc;
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let original = game_logic::EgoGenerationInput {
                    maximum: 1000.0, current: 100.0, days: 4, wisdom: 10, charisma: 12,
                };
                let first = cached_ego_plan(ui, original);
                assert!(Arc::ptr_eq(&first, &cached_ego_plan(ui, original)));
                for changed in [
                    game_logic::EgoGenerationInput { maximum: 900.0, ..original },
                    game_logic::EgoGenerationInput { current: 200.0, ..original },
                    game_logic::EgoGenerationInput { days: 5, ..original },
                    game_logic::EgoGenerationInput { wisdom: 15, ..original },
                    game_logic::EgoGenerationInput { charisma: 17, ..original },
                    game_logic::EgoGenerationInput { current: -1.0, ..original },
                ] {
                    let cached = cached_ego_plan(ui, changed);
                    assert!(!Arc::ptr_eq(&first, &cached));
                    assert!(Arc::ptr_eq(&cached, &cached_ego_plan(ui, changed)));
                    assert_eq!(format!("{:?}", cached.as_ref()),
                        format!("{:?}", game_logic::calculate_ego_generation(changed)));
                }
                assert!(cached_ego_plan(ui, original).is_ok());
            });
        });
    }
    fn finish_calculation(app: &mut SimGuiApp) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.background_job.is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "background calculation failed to finish"
            );
            app.poll_job();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn long_running_bulk_job_can_be_cancelled_from_ui() {
        let mut app = SimGuiApp::new();
        app.bulk_runs = 1_000_000;
        app.run_bulk_sim();
        assert!(app.background_job.is_some());
        assert!(app.bulk_result.is_none());
        app.background_job.as_ref().unwrap().control.cancel();
        finish_calculation(&mut app);
        assert!(app.bulk_result.is_none());
        assert_eq!(app.job_message.as_deref(), Some("Calculation cancelled."));
    }

    #[test]
    fn changed_fighters_do_not_receive_results_from_old_settings() {
        let mut app = SimGuiApp::new();
        app.bulk_runs = 1;
        app.run_bulk_sim();
        app.players[0].level += 1;
        finish_calculation(&mut app);
        assert!(app.bulk_result.is_none());
        assert!(app.job_message.unwrap().contains("settings changed"));
    }

    #[test]
    fn dps_and_damage_plot_workers_publish_complete_results() {
        let mut app = SimGuiApp::new();
        app.dps_iterations = 2;
        app.dps_duration_seconds = 10;
        app.run_dps_test();
        finish_calculation(&mut app);
        assert_eq!(app.dps_result.as_ref().unwrap().iterations, 2);
        assert!(app.start_job(super::JobKind::Plot {
            player_idx: 0,
            iterations: 100
        }));
        finish_calculation(&mut app);
        let plot = app.damage_roll_plots[0].as_ref().unwrap();
        assert_eq!(plot.iterations, 100);
        assert!(!plot.lines.is_empty());
        for line in &plot.lines {
            assert!((line.values.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        }
    }

    use super::*;

    fn app_fixture() -> SimGuiApp {
        SimGuiApp::with_presets(
            Catalog::new(Vec::new()),
            Catalog::new(Vec::new()),
            Vec::new(),
            None,
        )
    }

    #[test]
    fn knockdown_draws_fighter_on_ground_in_both_directions() {
        let app = app_fixture();
        for facing in [-1.0, 1.0] {
            for knocked_back in [false, true] {
                let context = egui::Context::default();
                let base = Pos2::new(100.0, 100.0);
                let output = context.run(egui::RawInput::default(), |ctx| {
                    let painter = ctx.layer_painter(egui::LayerId::background());
                    app.draw_person(
                        &painter, base, facing, Color32::RED, false, knocked_back,
                        WeaponIcon::Other, false,
                    );
                });
                let head = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Circle(circle) if circle.fill == Color32::RED => Some(circle.center),
                    _ => None,
                }).expect("fighter head should be drawn");
                assert_eq!(head, if knocked_back {
                    Pos2::new(base.x + facing * 22.0, base.y - 6.0)
                } else {
                    Pos2::new(base.x, base.y - 34.0)
                });
            }
        }
    }

    fn manual_spell_app() -> SimGuiApp {
        use hackmaster_sim::core::magic::SpellCastAi;
        let mut app = app_fixture();
        app.players[0].level = 10;
        for id in ["echo_strike", "spell_chronoblur", "spell_streamline"] {
            app.players[0].magic.learn_spell(id);
            app.players[0].magic.spell_ai.insert(id.into(), SpellCastAi::Manual);
        }
        app.reset_positions();
        app
    }

    #[test]
    fn manual_echo_at_second_zero_survives_start_and_arms() {
        let mut app = manual_spell_app();
        app.handle_spell_action(0, game_logic::SpellAction::Cast("echo_strike".into()));
        assert!(app.spell_error.is_none());
        assert!(app.sim.combatants[0].state.magic.armed_echo.is_some());
        app.prepare_to_advance();
        assert!(app.sim.combatants[0].state.magic.armed_echo.is_some());
        app.running = true;
        app.update_sim(1.0);
        app.update_sim(1.0);
        assert!(app.sim.combatants[0].state.magic.armed_echo.is_some());
    }

    #[test]
    fn manual_spells_survive_next_second_without_restarting_cast_timers() {
        for (id, seconds) in [("echo_strike", 1), ("spell_chronoblur", 2), ("spell_streamline", 5)] {
            let mut app = manual_spell_app();
            app.handle_spell_action(0, game_logic::SpellAction::Cast(id.into()));
            for _ in 0..=seconds {
                app.prepare_to_advance();
                app.sim.tick();
            }
            assert!(app.sim.combatants[0].state.magic.casting.is_none());
            assert!(app.sim.combatants[0].state.magic.started_spells.iter().any(|started| started == id));
            if id == "echo_strike" {
                assert!(app.sim.combatants[0].state.magic.armed_echo.is_some());
            } else {
                assert!(app.sim.combatants[0].state.has_active_effect(id));
            }
        }
    }

    #[test]
    fn failed_cast_error_persists_until_success_or_reset() {
        let mut app = manual_spell_app();
        app.sim.combatants[0].magic.loadout.arms_restricted = true;
        app.handle_spell_action(0, game_logic::SpellAction::Cast("echo_strike".into()));
        assert!(app.spell_error.as_ref().unwrap().1.contains("Somatic"));
        app.update_sim(0.1);
        assert!(app.spell_error.is_some());
        app.sim.combatants[0].magic.loadout.arms_restricted = false;
        app.handle_spell_action(0, game_logic::SpellAction::Cast("echo_strike".into()));
        assert!(app.spell_error.is_none());
        app.handle_spell_action(0, game_logic::SpellAction::Cast("echo_strike".into()));
        assert!(app.spell_error.is_some());
        app.reset_positions();
        assert!(app.spell_error.is_none());
    }

    #[test]
    fn cancelling_before_next_second_has_no_fatigue_or_recovery_penalty() {
        for id in ["spell_chronoblur", "spell_streamline"] {
            let mut app = manual_spell_app();
            let recovery = app.sim.combatants[0].state.magic.primary_recovery_until;
            app.handle_spell_action(0, game_logic::SpellAction::Cast(id.into()));
            app.handle_spell_action(0, game_logic::SpellAction::Cancel);
            assert!(app.spell_error.is_none());
            assert!(app.sim.combatants[0].state.magic.fatigue.is_none());
            assert_eq!(app.sim.combatants[0].state.magic.primary_recovery_until, recovery);
            app.prepare_to_advance();
            app.sim.tick();
            assert!(app.sim.combatants[0].state.magic.fatigue.is_none());
            assert!(app.sim.combatants[0].state.magic.casting.is_none());
        }
    }

    #[test]
    fn starting_a_fresh_fight_still_applies_character_edits() {
        let mut app = manual_spell_app();
        app.players[0].level = 15;
        app.prepare_to_advance();
        assert_eq!(app.sim.combatants[0].magic.level, 15);
        app.handle_spell_action(0, game_logic::SpellAction::Cast("echo_strike".into()));
        app.sim.done = true;
        app.prepare_to_advance();
        assert!(!app.sim.done);
        assert!(app.sim.combatants[0].state.magic.casting.is_none());
    }

    #[test]
    fn wren_knockback_keeps_arthurs_melee_count_while_he_closes() {
        use hackmaster_sim::core::rng::SimRng;

        let mut app = SimGuiApp::new();
        app.apply_default_fighter_preset(0, "Arthur Du Randt", None);
        app.apply_default_fighter_preset(1, "Wren", None);
        // Exercise a single ordinary knock-back so Arthur stays on his feet.
        app.players[1].default_weapon_style_ids = Some(Vec::new());
        app.players[0].knockback_step -= 5;
        // Seed 2 gives a five-foot push, seed 4 a miss. A slow return also
        // checks an overdue swing and a swing still on cooldown after closing.
        for (seed, knockback, return_speed, existing_due, expected_swing) in [
            (2, 5.0, 20.0, None, 6),
            (4, 0.0, 20.0, None, 6),
            (2, 5.0, 2.0, None, 8),
            (2, 5.0, 2.0, Some(10.0), 10),
        ] {
            app.reset_positions();
            app.sim.set_rng(SimRng::from_seed(seed));
            while app.sim.elapsed_seconds < 5 { app.sim.tick(); }
            if let Some(due) = existing_due {
                app.sim.combatants[0].state.next_attack_time_primary = Some(due);
            }
            app.sim.tick();
            let opening = &app.sim.combat_events[0];
            assert_eq!((opening.time, opening.attacker_idx), (5, 1));
            assert!(matches!(&opening.kind, sim::CombatEventKind::Attack(hit)
                if hit.knockback_ft == knockback));
            assert_eq!(app.sim.combatants[0].state.next_attack_time_primary,
                Some(existing_due.unwrap_or(6.0)));

            // Wren stands her ground so Arthur must cover the full distance.
            app.sim.combatants[1].sheet.mobility.move_speed = 0.0;
            app.sim.combatants[0].sheet.mobility.move_speed = return_speed;
            while app.sim.elapsed_seconds <= expected_swing { app.sim.tick(); }
            let first = app.sim.combat_events.iter().find(|e| e.attacker_idx == 0
                && matches!(e.kind, sim::CombatEventKind::Attack(_))).unwrap();
            assert_eq!(first.time, expected_swing);
            assert_eq!(app.sim.combatants[0].state.next_attack_time_primary,
                Some(expected_swing as f32 + app.sim.combatants[0].sheet.offense.weapon.speed));
        }
    }

    #[test]
    fn mounted_wren_impaler_against_errit_uses_five_damage_knockback_steps() {
        let presets = data::load_fighter_presets("data/sim/fighter_presets.json").unwrap();
        let mut app = app_fixture();
        for (index, name) in [(0, "Wren"), (1, "Errit")] {
            let preset = presets.entries().iter().find(|p| p.name == name).unwrap();
            apply_fighter_preset(&mut app.players[index], preset, &app.weapon_catalog,
                &app.armor_catalog, &app.shield_catalog, &app.race_catalog);
        }
        app.players[0].weapon_id = find_weapon_id_by_name(&app.weapon_catalog, "Lance").unwrap();
        app.players[0].mounted = true;
        app.players[0].mounted_combat.trot_or_faster = true;
        app.reset_positions();
        let rule = sim::knockback_rule_for_attack(&app.sim.combatants[0], &app.sim.combatants[1],
            Some(sim::WeaponSlot::Primary), false, false);
        assert_eq!(rule.base_threshold, 15);
        assert_eq!(rule.weapon_adjustment, -5);
        assert_eq!(rule.mounted_adjustment, -5);
        assert_eq!(rule.damage_per_step, 5);
        assert_eq!(rule.distance_ft(38), 70.0);
    }

    #[test]
    fn volfango_presets_load_and_save_conditional_called_shot_tactics() {
        use hackmaster_sim::core::tactics::{
            TacticalChannel, TacticalContext, TacticalDecisionPoint, evaluate_channel,
        };
        let presets = data::load_fighter_presets("data/sim/fighter_presets.json").unwrap();
        let mut app = app_fixture();
        let volfangos: Vec<_> = presets
            .entries()
            .iter()
            .filter(|preset| preset.name.starts_with("Volfango Drakos"))
            .collect();
        assert_eq!(volfangos.len(), 2);
        for preset in volfangos {
            apply_fighter_preset(
                &mut app.players[0],
                preset,
                &app.weapon_catalog,
                &app.armor_catalog,
                &app.shield_catalog,
                &app.race_catalog,
            );
            let policy = &app.players[0].tactical_policy;
            assert!(policy.enabled);
            for (dr, expected) in [
                (6.0, TacticalAction::NormalAttack),
                (7.0, TacticalAction::NormalAttack),
                (8.0, TacticalAction::CalledShot),
            ] {
                let context = TacticalContext {
                    enemy_dr: dr,
                    ..Default::default()
                };
                assert_eq!(
                    evaluate_channel(
                        policy,
                        TacticalDecisionPoint::NextAttackOpportunity,
                        TacticalChannel::AttackMode,
                        &context
                    )
                    .action,
                    expected
                );
                assert_eq!(
                    evaluate_channel(
                        policy,
                        TacticalDecisionPoint::NextAttackOpportunity,
                        TacticalChannel::Stance,
                        &context
                    )
                    .action,
                    TacticalAction::FightDefensively { penalty: 8 }
                );
            }
            let saved = fighter_preset_from_player(
                &app.players[0],
                &app.weapon_catalog,
                &app.armor_catalog,
                &app.shield_catalog,
                &preset.name,
            );
            let restored: FighterPreset =
                serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
            assert_eq!(restored.tactical_policy, *policy);
            app.reset_positions();
            assert_eq!(
                app.sim.combatants[0].tactical_policy,
                preset.tactical_policy
            );
        }
        // Loading an older preset without tactics also clears the previous fighter's rules.
        let legacy = presets
            .entries()
            .iter()
            .find(|preset| preset.name == "Arthur Du Randt")
            .unwrap();
        apply_fighter_preset(
            &mut app.players[0],
            legacy,
            &app.weapon_catalog,
            &app.armor_catalog,
            &app.shield_catalog,
            &app.race_catalog,
        );
        assert!(app.players[0].tactical_policy.is_default());
    }

    #[test]
    fn both_volfango_presets_can_cast_echo_without_completed_spell_fatigue() {
        let presets = hackmaster_sim::data::load_fighter_presets("data/sim/fighter_presets.json").unwrap();
        let volfangos: Vec<_> = presets.entries().iter().filter(|preset| preset.name.starts_with("Volfango Drakos")).collect();
        assert_eq!(volfangos.len(), 2);
        for preset in volfangos {
            let mut app = app_fixture();
            apply_fighter_preset(&mut app.players[0], preset, &app.weapon_catalog, &app.armor_catalog, &app.shield_catalog, &app.race_catalog);
            app.reset_positions();
            assert_eq!(app.players[0].level, 9);
            let talents = app.sim.combatants[0].magic.talents;
            assert_eq!(talents.diminish_spell_fatigue, 5);
            assert!(talents.mitigate_spell_fatigue);
            assert!(talents.decimate_spell_fatigue);
            assert!(talents.eliminate_spell_fatigue);
            assert_eq!(talents.fatigue_seconds(1), 0);
            app.handle_spell_action(0, game_logic::SpellAction::Cast("echo_strike".into()));
            assert!(app.spell_error.is_none(), "{:?}", app.spell_error);
            app.prepare_to_advance();
            app.sim.tick();
            app.sim.tick();
            assert!(app.sim.combatants[0].state.magic.armed_echo.is_some());
            assert!(app.sim.combatants[0].state.magic.fatigue.is_none());
            assert!(app.sim.combatants[0].state.magic.primary_recovery_until > 1.0);
        }
    }

    #[test]
    fn web_starting_arthur_uses_the_current_sheet_with_a_saved_roster() {
        let bundled = data::bundled_arthur_preset();
        let mut saved = bundled.clone();
        saved.name = "Arthur du Randt".into();
        saved.armor_material_tier = 2;
        saved.strength_pct = 75;
        let mut app = app_fixture();
        let id = app.fighter_presets.push(saved.clone());
        app.apply_default_fighter_preset(0, &bundled.name, Some(&bundled));
        app.reset_positions();

        let player = &app.players[0];
        assert_eq!(app.armor_catalog.get(player.armor_id).unwrap().label, "Platemail (Northern)");
        assert_eq!((player.armor_material_tier, player.strength_pct), (5, 10));
        assert_eq!(app.sim.combatants[0].sheet.defense.armor_dr, 15);
        assert!(player.fighter_preset.is_none() && player.race_applied);
        assert!(preset_name_belongs_to_other_fighter(player, &app.fighter_presets));
        assert!(app.fighter_presets.get(id) == Some(&saved));

        app.fighter_presets = Catalog::new(Vec::new());
        for _ in 0..2 {
            app.apply_default_fighter_preset(0, &bundled.name, Some(&bundled));
            assert_eq!(app.fighter_presets.len(), 1);
            let selected = app.players[0].fighter_preset.unwrap();
            assert!(app.fighter_presets.get(selected) == Some(&bundled));
            assert_eq!(app.players[0].armor_material_tier, 5);
        }
    }

    #[test]
    fn changing_a_preset_race_survives_saving_without_reapplying_bonuses() {
        let mut app = SimGuiApp::new();
        let player = &mut app.players[0];
        let original = data::bundled_arthur_preset();
        apply_fighter_preset(player, &original, &app.weapon_catalog, &app.armor_catalog,
            &app.shield_catalog, &app.race_catalog);
        let arborite = app.race_catalog.iter().find(|r| r.id == "arborite");
        player.dex_base = 24;
        game_logic::change_player_race(player, &app.race_catalog, arborite, &app.talent_catalog);
        assert_eq!((player.strength_base, player.dex_base, player.wisdom), (17, 25, 10));
        assert!(!player.talents.iter().any(|t| t.id == "remarkability"));
        let saved = fighter_preset_from_player(player, &app.weapon_catalog, &app.armor_catalog,
            &app.shield_catalog, "Changed Arthur");
        apply_fighter_preset(player, &saved, &app.weapon_catalog, &app.armor_catalog,
            &app.shield_catalog, &app.race_catalog);
        let midlander = app.race_catalog.iter().find(|r| r.id == "midlander");
        game_logic::change_player_race(player, &app.race_catalog, midlander, &app.talent_catalog);
        assert_eq!((player.strength_base, player.dex_base, player.wisdom), (19, 24, 13));
        assert_eq!((player.dex_pct, player.strength_pct), (97, 10));
    }

    #[test]
    fn fighter_preset_round_trips_exact_fractionals_and_defaults_missing_fields() {
        let mut app = app_fixture();
        let player = &mut app.players[0];
        let fractions = |p: &PlayerConfig| [
            p.strength_pct, p.dex_pct, p.intelligence_pct, p.wisdom_pct,
            p.constitution_pct, p.looks_pct, p.charisma_pct,
        ];
        let expected = [37, 50, 51, 100, 2, 17, 83];
        [player.strength_pct, player.dex_pct, player.intelligence_pct, player.wisdom_pct,
            player.constitution_pct, player.looks_pct, player.charisma_pct] = expected;
        let preset = fighter_preset_from_player(
            player, &app.weapon_catalog, &app.armor_catalog, &app.shield_catalog, "Fractionals",
        );
        let mut json = serde_json::to_value(preset).unwrap();
        let mut load = |json| {
            let preset = serde_json::from_value(json).unwrap();
            let restored = &mut app.players[1];
            apply_fighter_preset(restored, &preset, &app.weapon_catalog, &app.armor_catalog,
                &app.shield_catalog, &app.race_catalog);
            fractions(restored)
        };
        assert_eq!(load(json.clone()), expected);
        for key in ["intelligence_pct", "wisdom_pct", "constitution_pct", "looks_pct", "charisma_pct"] {
            json.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(load(json), [37, 50, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn default_arthur_uses_the_supplied_level_ten_character_sheet() {
        let app = SimGuiApp::new();
        let p = &app.players[0];
        assert_eq!(p.name, "Arthur Du Randt");
        let stored = app.fighter_presets.entries().iter().find(|p| p.name == "Arthur Du Randt").unwrap();
        assert_eq!((stored.strength_pct, stored.dex_pct), (10, 97));
        assert_eq!((p.level, p.strength_base, p.strength_pct, p.intelligence), (10, 19, 10, 12));
        assert_eq!((p.wisdom, p.dex_base, p.dex_pct, p.constitution, p.looks, p.charisma), (13, 16, 97, 16, 8, 8));
        assert_eq!(p.progression.health, ProgressionTier::V);
        assert_eq!((p.weapon_material_tier, p.armor_material_tier), (5, 5));
        assert_eq!((p.racial_talents.age_years, p.magic.body_weight_lbs), (19, 178));
        let unarmed = p.mastery(WeaponGroup::Unarmed);
        assert_eq!((unarmed.attack, unarmed.damage, unarmed.speed, unarmed.defense), (1, 1, 1, 2));
        assert_eq!(p.mastery(WeaponGroup::Ensnaring).defense, 1);
        assert_eq!(p.mastery(WeaponGroup::SmallSwords).defense, 1);
        let polearms = p.mastery(WeaponGroup::Polearms);
        assert_eq!((polearms.attack, polearms.damage, polearms.speed, polearms.defense), (5, 5, 5, 4));
        let fighter = &app.sim.combatants[0];
        let sheet = &fighter.sheet;
        assert_eq!((sheet.vitals.max_hp, sheet.vitals.threshold_of_pain), (71, 29));
        assert_eq!((sheet.vitals.trauma_die_sides, sheet.vitals.constitution / 2), (12, 8));
        assert_eq!((sheet.offense.weapon.name.as_str(), sheet.defense.armor_dr), ("Halberd", 15));
        assert_eq!(sheet.offense.weapon.speed, 7.0);
        use hackmaster_sim::core::magic::{MagicSaveKind, SpellTags};
        let saves = [MagicSaveKind::Physical, MagicSaveKind::Dodge, MagicSaveKind::Mental]
            .map(|kind| fighter.magic_save_bonus(kind, SpellTags::default()));
        assert_eq!(saves, [13, 13, 12]);
        let summary = game_logic::player_summary(p, &app.weapon_catalog, &app.armor_catalog,
            &app.shield_catalog, &app.talent_catalog);
        assert_eq!(summary.roll.attack_bonus, 21);
        assert_eq!(summary.defense.melee_roll_label, "Defense roll (melee): d20p + 11");
        assert_eq!(sheet.offense.weapon.armor_penetration, 2);
        assert_eq!(summary.derived.initiative_mod, 0);
        assert_eq!(summary.roll.strength_damage, 19); // The halberd's dice expression adds another +3.
        assert!(p.talents.iter().any(|t| t.id == "quiet_river"));
    }

    #[test]
    fn paired_weapon_editor_renders_without_changing_saved_equipment_options() {
        fn text_of(shape: &egui::epaint::Shape, text: &mut String) {
            match shape {
                egui::epaint::Shape::Text(s) => {text.push_str(&s.galley.job.text);text.push('\n');}
                egui::epaint::Shape::Vec(shapes) => for s in shapes {text_of(s,text);},
                _ => {}
            }
        }
        let app = app_fixture();
        let mut player = app.players[0].clone();
        let setup = sim::RangedWeaponSetup { weapon: "Shortbow".into(), material_tier: 2,
            projectile_material_tier: 1, iron: true, called_shot: Some(true), default_style_ids: Some(vec!["whistling_wind".into()]),
            start_with: sim::WeaponSetup::Melee, auto_switch_to_melee: false };
        player.ranged_weapon_setup = Some(setup.clone());
        player.talents.push(TalentSelection { ignore_level_requirement: false, id: "whistling_wind".into(), rank: 1, weapon: None });
        player.proficiencies.push("Shortbow".into());
        player.ranged_styles.whistling_wind_pace = sim::BowPace::Run;
        let original = serde_json::to_value(&player).unwrap();
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 1600.0))),
            ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| {
            render_weapon_setups_editor(ui, "paired_test", &mut player, &app.weapon_catalog);
        }); });
        let mut text = String::new();
        for shape in output.shapes {text_of(&shape.shape, &mut text);}
        assert!(text.contains("Automatically draw melee before engagement"));
        assert!(text.contains("Ranged setup") && text.contains("Melee setup"));
        assert!(!text.contains("Called shot (ranged setup)"));
        assert!(!text.contains("Weapon Style"));
        assert!(!text.contains("Whistling Wind pace"));
        assert_eq!(player.ranged_weapon_setup, Some(setup.clone()));
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 1600.0))),
            ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| {
            render_ranged_combat_maneuvers(ui, "paired_test", &mut player, &app.weapon_catalog, &app.armor_catalog, &app.shield_catalog, &app.talent_catalog);
        }); });
        let mut text = String::new();
        for shape in output.shapes { text_of(&shape.shape, &mut text); }
        assert!(text.contains("Ranged setup — Shortbow"));
        assert!(text.contains("Called shot (ranged setup)"));
        assert!(text.contains("Weapon Style"));
        assert!(text.contains("Whistling Wind pace"));
        assert!(text.contains("Run (-4 attack)"));
        assert_eq!(serde_json::to_value(&player).unwrap(), original);
        assert_eq!(player.ranged_weapon_setup, Some(setup));
    }

    #[test]
    fn magic_preset_save_load_and_simulation_reset_preserve_configuration() {
        use hackmaster_sim::core::magic::*;
        let mut app = app_fixture();
        app.players[0].level = 10;
        app.players[0].magic = MagicLoadout {
            known_spells: vec!["echo_strike".into(), "spell_chronoblur".into(), "spell_streamline".into()],
            spell_ai: [("echo_strike".into(), SpellCastAi::AsOftenAsPossible), ("spell_chronoblur".into(), SpellCastAi::Manual)].into(),
            chronoblur_duration_ranks: 2,
            streamline_duration_ranks: 3,
            streamline_radius_ranks: 4,
            auto_cast: AutoCast::AtStart,
            echo_strike: EchoStrikeOptions {
                full_damage: true,
                ..EchoStrikeOptions::default()
            },
            essences: vec![EssencePool {
                essence_id: "test".into(),
                proficiency: EssenceProficiency::V,
                capacity: 500,
                current: 450,
            }],
            ..MagicLoadout::default()
        };
        app.players[0].ranged_weapon_setup = Some(sim::RangedWeaponSetup {
            weapon: "Shortbow".into(), material_tier: 2, projectile_material_tier: 1, iron: true, called_shot: Some(true),
            default_style_ids: Some(vec![]), start_with: sim::WeaponSetup::Melee, auto_switch_to_melee: false,
        });
        app.players[0].iron_weapon = true;
        app.players[0].offhand_iron_weapon = true;
        app.players[0].racial_talents.age_years = 650;
        app.players[0].racial_talents.average_artistry_painting = true;
        app.players[0].racial_talents.warpaint_prepared = true;
        app.players[0].impaler_direction = sim::ImpalerDirection::North;
        app.players[0].ranged_styles = sim::RangedStyleConfig {
            whistling_wind_pace: sim::BowPace::Run,
            gravesend_aim: sim::GravesendAim::ForceTrauma,
        };
        let saved = fighter_preset_from_player(
            &app.players[0],
            &app.weapon_catalog,
            &app.armor_catalog,
            &app.shield_catalog,
            "Magic fixture",
        );
        let restored: FighterPreset =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        let mut loaded = PlayerConfig::new("Loaded", app.players[0].weapon_id);
        apply_fighter_preset(
            &mut loaded,
            &restored,
            &app.weapon_catalog,
            &app.armor_catalog,
            &app.shield_catalog,
            &app.race_catalog,
        );
        assert_eq!(loaded.magic, app.players[0].magic);
        assert_eq!(loaded.impaler_direction, sim::ImpalerDirection::North);
        assert_eq!(loaded.ranged_styles, app.players[0].ranged_styles);
        assert_eq!(loaded.ranged_weapon_setup, app.players[0].ranged_weapon_setup);
        assert_eq!(loaded.iron_weapon, app.players[0].iron_weapon);
        assert_eq!(loaded.offhand_iron_weapon, app.players[0].offhand_iron_weapon);
        assert_eq!(loaded.racial_talents, app.players[0].racial_talents);
        app.players[0] = loaded;
        app.reset_positions();
        assert_eq!(app.sim.combatants[0].magic.loadout, app.players[0].magic);
        app.sim.tick();
        assert!(app.sim.combatants[0].state.magic.armed_echo.is_some());
    }

    #[test]
    fn spell_editor_renders_json_help_for_each_spell_and_mode() {
        use hackmaster_sim::core::magic::*;
        fn collect_text(shape: &egui::epaint::Shape, text: &mut String) {
            match shape {
                egui::epaint::Shape::Text(shape) => {
                    text.push_str(&shape.galley.job.text);
                    text.push('\n');
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes { collect_text(shape, text); }
                }
                _ => {}
            }
        }
        let app = app_fixture();
        for original in spell_catalog() {
            for mode in SpellCastAi::ALL {
                let mut player = app.players[0].clone();
                player.magic = MagicLoadout::default();
                player.magic.learn_spell(&original.id);
                player.magic.spell_ai.insert(original.id.clone(), mode);
                let mut spell = original.clone();
                let expected = format!("JSON help for {} in {}", spell.id, mode.label());
                match mode {
                    SpellCastAi::AtFightStart => spell.casting_help.use_once = expected.clone(),
                    SpellCastAi::Manual => spell.casting_help.manual = expected.clone(),
                    SpellCastAi::AsOftenAsPossible => spell.casting_help.as_often_as_possible = expected.clone(),
                }
                let ctx = egui::Context::default();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1000.0))),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_magic_editor_with_catalog(ui, "json_test", &mut player, std::slice::from_ref(&spell));
                    });
                });
                let mut text = String::new();
                for shape in output.shapes { collect_text(&shape.shape, &mut text); }
                assert!(text.contains(&expected), "Missing catalog help: {text}");
                assert!(text.contains(mode.label()));
                assert!(!text.contains("recommended timing"));
                if spell.kind != SpellKind::EchoStrike {
                    assert!(!text.to_lowercase().contains("echo"));
                }
                assert_eq!(player.magic.ai_for(&spell.id), mode);
            }
        }
    }

    #[test]
    fn spell_picker_renders_with_ep_ignored_and_preserves_legacy_pool_data() {
        use hackmaster_sim::core::magic::*;
        let app = app_fixture();
        let mut player = app.players[0].clone();
        for spell in spell_catalog() { player.magic.learn_spell(&spell.id); }
        let ctx = egui::Context::default();
        for count in [0, 2] {
            player.magic.essences = (0..count)
                .map(|index| EssencePool {
                    essence_id: format!("Essence {index}"),
                    proficiency: EssenceProficiency::V,
                    capacity: 500,
                    current: 450,
                })
                .collect();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560.0, 740.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| render_magic_editor(ui, "test_magic", &mut player));
                });
            });
            assert!(!output.shapes.is_empty());
            assert_eq!(player.magic.essences.len(), count);
        }
    }

    #[test]
    fn ego_calculator_starts_with_arthurs_saved_attributes() {
        let fixtures: Vec<FighterPreset> =
            serde_json::from_str(include_str!("../test_support/fighters.json")).unwrap();
        let arthur = fixtures
            .into_iter()
            .find(|p| p.name == "Halberd fixture")
            .unwrap();
        for (wisdom, charisma) in [(13, 9), (17, 11)] {
            let mut preset = arthur.clone();
            preset.name = "Arthur Du Randt".to_string();
            preset.wisdom = wisdom;
            preset.charisma = charisma;
            let app = SimGuiApp::with_presets(
                Catalog::new(Vec::new()),
                Catalog::new(vec![preset]),
                Vec::new(),
                None,
            );
            assert_eq!(app.ego_tool.wisdom, u32::from(wisdom));
            assert_eq!(app.ego_tool.charisma, u32::from(charisma));
        }
    }

    #[test]
    fn reopening_customize_refreshes_tactical_draft_from_live_policy() {
        let active = TacticalPolicy {
            enabled: true,
            rules: vec![TacticalRule::new(
                TacticalAction::NormalAttack,
                vec![TacticalCondition::Always],
            )],
        };
        let mut draft = TacticalPolicy::default();

        assert!(sync_tactical_draft_on_open(
            false, true, &active, &mut draft
        ));
        assert_eq!(draft, active);
        assert!(!sync_tactical_draft_on_open(
            true, true, &active, &mut draft
        ));
    }

    #[test]
    fn tactical_enable_checkbox_updates_live_policy() {
        let mut active = TacticalPolicy {
            enabled: true,
            rules: vec![TacticalRule::new(
                TacticalAction::Jab,
                vec![TacticalCondition::MyWeaponCanJab { value: true }],
            )],
        };
        let saved_rules = active.rules.clone();
        let mut draft = active.clone();
        draft.enabled = false;

        apply_tactical_enabled_toggle(&mut active, &draft).expect("disable should be valid");
        assert!(!active.enabled);
        assert_eq!(active.rules, saved_rules);

        draft.enabled = true;
        draft.rules = vec![TacticalRule::new(
            TacticalAction::NormalAttack,
            vec![TacticalCondition::Always],
        )];
        apply_tactical_enabled_toggle(&mut active, &draft).expect("enable should be valid");
        assert_eq!(active, draft);
    }

    #[test]
    fn tactical_rule_edits_immediately_replace_live_policy_and_survive_reopen() {
        let mut active = TacticalPolicy {
            enabled: true,
            rules: vec![
                TacticalRule::new(
                    TacticalAction::Jab,
                    vec![TacticalCondition::MyWeaponCanJab { value: true }],
                ),
                TacticalRule::new(
                    TacticalAction::NormalAttack,
                    vec![TacticalCondition::Always],
                ),
            ],
        };
        let mut draft = active.clone();
        draft.rules[0].enabled = false;
        draft.rules.remove(1);

        assert!(
            apply_tactical_ui_policy(&mut active, &draft).expect("edited policy should be valid")
        );
        assert_eq!(active, draft);
        assert!(!active.rules[0].enabled);
        assert_eq!(active.rules.len(), 1);

        let mut reopened_draft = TacticalPolicy::default();
        assert!(sync_tactical_draft_on_open(
            false,
            true,
            &active,
            &mut reopened_draft,
        ));
        assert_eq!(reopened_draft, draft);
    }

    #[test]
    fn deleting_every_tactical_rule_immediately_clears_live_policy() {
        let mut active = TacticalPolicy {
            enabled: true,
            rules: vec![TacticalRule::new(
                TacticalAction::NormalAttack,
                vec![TacticalCondition::Always],
            )],
        };
        let draft = TacticalPolicy {
            enabled: true,
            rules: Vec::new(),
        };

        assert!(
            apply_tactical_ui_policy(&mut active, &draft).expect("empty policy should be valid")
        );
        assert!(active.rules.is_empty());
    }

    #[test]
    fn simulation_rebuild_uses_policy_applied_from_tactical_ui() {
        let mut app = app_fixture();
        let draft = TacticalPolicy {
            enabled: true,
            rules: vec![TacticalRule::new(
                TacticalAction::NormalAttack,
                vec![TacticalCondition::Always],
            )],
        };

        assert!(
            apply_tactical_ui_policy(&mut app.players[0].tactical_policy, &draft)
                .expect("UI policy should be valid")
        );
        app.reset_positions();

        assert_eq!(app.players[0].tactical_policy, draft);
        assert_eq!(app.sim.combatants[0].tactical_policy, draft);
    }

    #[test]
    fn fight_view_shows_retreat_and_keeps_both_fighters_on_screen() {
        let config = SimConfig::new(200.0, 1.0);
        let opening = fight_view_tiles(config, [5, 205]);
        assert_eq!(fight_view_tiles(config, [-10, 185]), opening);
        for positions in [[-295, -245], [600, 540], [-2_000, 2_000]] {
            let view = fight_view_tiles(config, positions);
            for x in positions {
                assert!(view.start < f64::from(x) && f64::from(x) < view.end);
            }
        }
    }

    #[test]
    fn maximum_start_distance_builds_a_valid_simulation_grid() {
        let config = SimConfig::new(MAX_START_DISTANCE_FT, 1.0);

        assert_eq!(config.start_distance, 4_000.0);
        assert!(config.grid_width > 4_000);
    }

    #[test]
    fn changing_start_distance_resizes_grid_and_respawns_at_requested_distance() {
        let mut app = app_fixture();

        app.sim.config.set_start_distance(MAX_START_DISTANCE_FT);
        app.reset_positions();

        assert_eq!(app.sim.distance(), MAX_START_DISTANCE_FT);
        assert!(app.sim.config.grid_width > MAX_START_DISTANCE_FT as i32);
    }

    #[test]
    fn every_tactical_policy_change_preserves_cached_winrate() {
        let mut app = app_fixture();
        app.bulk_runs = 1;
        app.run_bulk_sim();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.background_job.is_some() {
            assert!(std::time::Instant::now() < deadline);
            app.poll_job();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(app.bulk_result.is_some());

        let enabled_draft = TacticalPolicy {
            enabled: true,
            rules: vec![TacticalRule::new(
                TacticalAction::NormalAttack,
                vec![TacticalCondition::Always],
            )],
        };
        assert!(
            apply_tactical_ui_policy(&mut app.players[0].tactical_policy, &enabled_draft)
                .expect("UI policy should be valid")
        );
        app.reset_positions();
        assert!(app.bulk_result.is_some());
        assert!(app.bulk_last_seed.is_some());

        let mut disabled_draft = enabled_draft;
        disabled_draft.enabled = false;
        apply_tactical_enabled_toggle(&mut app.players[0].tactical_policy, &disabled_draft)
            .expect("disabling tactics should be valid");
        app.reset_positions();
        assert!(app.bulk_result.is_some());
        assert!(app.bulk_last_seed.is_some());
    }

    #[test]
    fn disorder_wound_counts_complete_fifty_essence_bands() {
        assert_eq!(disorder_wound(1000, 549), 0);
        assert_eq!(disorder_wound(1000, 550), 1);
        assert_eq!(disorder_wound(1000, 450), 1);
        assert_eq!(disorder_wound(501, 300), 0);
        assert_eq!(disorder_wound(501, 301), 1);
    }

    #[test]
    fn upward_movement_from_below_equilibrium_causes_solar_wound() {
        assert_eq!(
            calculate_essence_wounds(1000, 350, 100),
            EssenceWoundResult {
                current_essence: 450,
                disorder_wound: 1,
                solar_wound: 2,
                lunar_wound: 0,
            }
        );
    }

    #[test]
    fn downward_movement_from_above_equilibrium_causes_lunar_wound() {
        assert_eq!(
            calculate_essence_wounds(1000, 650, -100),
            EssenceWoundResult {
                current_essence: 550,
                disorder_wound: 1,
                solar_wound: 0,
                lunar_wound: 2,
            }
        );
    }

    #[test]
    fn direction_or_unchanged_disorder_can_prevent_solar_and_lunar_wounds() {
        let moving_down_from_below = calculate_essence_wounds(1000, 400, -100);
        assert_eq!(moving_down_from_below.solar_wound, 0);
        assert_eq!(moving_down_from_below.lunar_wound, 0);

        let same_disorder_band = calculate_essence_wounds(1000, 420, 10);
        assert_eq!(same_disorder_band.solar_wound, 0);
        assert_eq!(same_disorder_band.lunar_wound, 0);
    }

    #[test]
    fn current_essence_is_clamped_to_the_valid_range() {
        assert_eq!(
            calculate_essence_wounds(1000, 900, i64::MAX).current_essence,
            1000
        );
        assert_eq!(
            calculate_essence_wounds(1000, 100, i64::MIN).current_essence,
            0
        );
    }

    #[test]
    fn fighter_editor_round_trip_preserves_each_group_even_when_unequipped() {
        let app = app_fixture();
        let mut player = app.players[0].clone();
        player.mastery_mut(WeaponGroup::Axes).attack = 3;
        player.mastery_mut(WeaponGroup::Spears).damage = 2;
        player.mastery_mut(WeaponGroup::SmallSwords).defense = 1;
        player.mastery_mut(WeaponGroup::Shields).speed = 4;
        let saved = fighter_preset_from_player(
            &player,
            &app.weapon_catalog,
            &app.armor_catalog,
            &app.shield_catalog,
            "Mastery round trip",
        );
        let json = serde_json::to_value(&saved).unwrap();
        assert!(json.get("masteries").is_none());
        let restored: FighterPreset = serde_json::from_value(json).unwrap();
        let mut loaded = PlayerConfig::new("Empty", app.weapon_catalog.first_id().unwrap());
        apply_fighter_preset(
            &mut loaded,
            &restored,
            &app.weapon_catalog,
            &app.armor_catalog,
            &app.shield_catalog,
            &app.race_catalog,
        );
        assert_eq!(loaded.weapon_masteries, player.weapon_masteries);
    }
}

#[cfg(test)]
#[path = "sim_gui/transport_tests.rs"]
mod transport_tests;
