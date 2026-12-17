//! Spell presentation values and actions; the GUI only renders catalog fields.

use crate::core::magic::{MagicError, MagicLoadout, SpellCatalogEntry, SpellKind};
use crate::sim::{SimState, SpellEffect, SpellRequest};

#[derive(Clone, Debug)]
pub enum SpellAction {
    Cast(String),
    Cancel,
    DismissEcho,
    StopChanneling,
}

pub fn apply_spell_action(
    sim: &mut SimState,
    caster: usize,
    action: SpellAction,
) -> Result<(), MagicError> {
    match action {
        SpellAction::Cast(id) => {
            if id == SpellKind::EchoStrike.id() {
                return sim.cast_echo_strike(caster);
            }
            let actor = sim
                .combatants
                .get(caster)
                .ok_or(MagicError::Incapacitated)?;
            let request = SpellRequest::from_loadout(&id, &actor.magic.loadout)?;
            sim.cast_spell(caster, request)
        }
        SpellAction::Cancel => sim.cancel_spell(caster),
        SpellAction::DismissEcho => sim.dismiss_echo_strike(caster),
        SpellAction::StopChanneling => sim.stop_channeling(caster),
    }
}

/// Use the actual runtime request so the displayed duration matches the effect.
pub fn spell_editor_summary(
    spell: &SpellCatalogEntry,
    loadout: &MagicLoadout,
) -> Result<String, MagicError> {
    let request = SpellRequest::from_catalog(spell, loadout)?;
    let duration = match request.effect {
        SpellEffect::EchoStrike(options) => options.duration_seconds()?.to_string(),
        SpellEffect::TimedBuff(ref buff) => buff.remaining_seconds.to_string(),
        SpellEffect::Configured(ref effect) => effect.duration.to_string(),
    };
    let mut summary = spell.summary.clone();
    if let SpellEffect::Configured(e) = &request.effect {
        for (key, value) in [
            (
                "duration_hours",
                (f64::from(e.duration) / 3600.0).to_string(),
            ),
            ("hits", e.hits.to_string()),
            ("dr", e.dr.to_string()),
            ("dice", e.dice.to_string()),
            ("projectiles", e.projectiles.to_string()),
            ("force", e.force.to_string()),
            ("width", e.width.to_string()),
            ("speed", e.speed.to_string()),
        ] {
            summary = summary.replace(&format!("{{{key}}}"), &value);
        }
    }
    Ok(summary
        .replace("{duration}", &duration)
        .replace(
            "{range}",
            &match &request.effect {
                SpellEffect::Configured(effect) => effect.range.to_string(),
                _ => "0".into(),
            },
        )
        .replace(
            "{radius}",
            &match &request.effect {
                SpellEffect::Configured(e) => e.radius.to_string(),
                SpellEffect::TimedBuff(b) => b.average_damage_radius.unwrap_or(0.0).to_string(),
                _ => "0".into(),
            },
        )
        .replace(
            "{echoes}",
            &(u64::from(loadout.echo_strike.additional_echoes) + 1).to_string(),
        )
        .replace(
            "{damage}",
            if loadout.echo_strike.full_damage {
                &spell.full_damage_text
            } else {
                &spell.half_damage_text
            },
        ))
}

pub fn echo_status_lines(state: &crate::sim::MagicState, now: u32) -> Vec<String> {
    let text = SpellKind::EchoStrike
        .catalog_entry()
        .echo_status
        .as_ref()
        .expect("validated echo status");
    let mut lines = Vec::new();
    if let Some(buff) = &state.armed_echo {
        lines.push(text.armed.replace(
            "{seconds}",
            &buff.expires_at.saturating_sub(now).to_string(),
        ));
    }
    for echo in &state.echoes {
        lines.push(
            text.pending
                .replace("{ordinal}", &(u64::from(echo.ordinal) + 1).to_string())
                .replace("{seconds}", &echo.due_at.saturating_sub(now).to_string())
                .replace("{damage}", &echo.damage.to_string()),
        );
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stoneskin_summary_and_cost_follow_all_three_amplifications() {
        let spell = crate::core::magic::spell_catalog()
            .iter()
            .find(|spell| spell.id == "stoneskin")
            .unwrap();
        assert_eq!(
            (spell.level, spell.base_cost, spell.casting_seconds),
            (8, 130, 10)
        );
        assert!(spell.components.somatic && spell.components.verbal);
        let mut loadout = MagicLoadout::default();
        assert_eq!(
            spell_editor_summary(spell, &loadout).unwrap(),
            "DR 21 · 1 blow(s) · 1 h"
        );
        loadout.spell_parameters = [
            ("stoneskin_hits".into(), 1),
            ("stoneskin_dr".into(), 2),
            ("stoneskin_duration".into(), 3),
        ]
        .into();
        let request = SpellRequest::from_catalog(spell, &loadout).unwrap();
        assert_eq!(request.total_cost, 130 + 150 + 2 * 25 + 3 * 5);
        assert_eq!(
            spell_editor_summary(spell, &loadout).unwrap(),
            "DR 23 · 2 blow(s) · 4 h"
        );
    }

    #[test]
    fn editor_summaries_follow_empowered_runtime_values_and_json_templates() {
        let mut loadout = MagicLoadout::default();
        loadout.echo_strike.extra_duration_seconds = 5;
        loadout.echo_strike.additional_echoes = 2;
        loadout.echo_strike.full_damage = true;
        loadout.chronoblur_duration_ranks = 2;
        loadout.streamline_duration_ranks = 3;
        loadout.streamline_radius_ranks = 4;
        for (kind, expected) in [
            (
                SpellKind::EchoStrike,
                "Armed for 20s · 3 echo(s) · full damage",
            ),
            (SpellKind::Chronoblur, "Duration: 120s"),
            (SpellKind::Streamline, "Duration: 480s · Radius: 70 ft"),
        ] {
            assert_eq!(
                spell_editor_summary(kind.catalog_entry(), &loadout).unwrap(),
                expected
            );
        }
        let mut spell = SpellKind::Chronoblur.catalog_entry().clone();
        spell.summary = "Custom duration {duration}".into();
        assert_eq!(
            spell_editor_summary(&spell, &loadout).unwrap(),
            "Custom duration 120"
        );
        loadout.echo_strike.delay_seconds = 0;
        assert_eq!(
            spell_editor_summary(SpellKind::EchoStrike.catalog_entry(), &loadout),
            Err(MagicError::InvalidEchoDelay)
        );
    }
}
