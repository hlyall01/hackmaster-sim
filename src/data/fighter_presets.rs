use crate::data::{preserve_invalid_presets, read_presets, recover_presets, write_presets};
use crate::game_logic::{FighterPreset, FighterPresetCatalog};
use serde::{Deserialize, Serialize};

const EMBEDDED_FIGHTER_PRESETS_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/data/sim/fighter_presets.json"
));

const LEGACY_ARTHUR_LEVEL9_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/data/sim/legacy/arthur_level9.json"
));

const LEGACY_ARTHUR_LEVEL10_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/data/sim/legacy/arthur_level10.json"
));

const RETIRED_REMARKABLE_ARTHURS: &str = include_str!("../../data/sim/legacy/remarkable_arthurs.json");

#[derive(Deserialize, Serialize)]
struct FighterPresetsFile {
    presets: Vec<FighterPreset>,
}

pub fn bundled_arthur_preset() -> FighterPreset {
    let bundled: FighterPresetsFile = serde_json::from_str(EMBEDDED_FIGHTER_PRESETS_JSON)
        .expect("valid bundled fighter presets");
    bundled
        .presets
        .into_iter()
        .find(|preset| preset.name == "Arthur Du Randt")
        .expect("bundled Arthur preset")
}

pub fn load_fighter_presets(path: &str) -> Result<FighterPresetCatalog, String> {
    let data = read_presets(path, EMBEDDED_FIGHTER_PRESETS_JSON)?;
    parse_fighter_presets(&data)
}

pub fn load_fighter_presets_recovering(path: &str) -> (FighterPresetCatalog, Option<String>) {
    recover_presets(path, EMBEDDED_FIGHTER_PRESETS_JSON, parse_fighter_presets)
}

fn parse_fighter_presets(data: &str) -> Result<FighterPresetCatalog, String> {
    let mut parsed: FighterPresetsFile =
        serde_json::from_str(data).map_err(|err| err.to_string())?;
    if data == EMBEDDED_FIGHTER_PRESETS_JSON {
        return Ok(FighterPresetCatalog::new(parsed.presets));
    }
    if parsed.presets.iter().any(|p| p.name.starts_with("Arthur Du Randt (Remarkable")) {
        let retired: Vec<FighterPreset> = serde_json::from_str(RETIRED_REMARKABLE_ARTHURS)
            .expect("valid retired Remarkable Arthur presets");
        parsed.presets.retain(|preset| !retired.contains(preset));
    }
    if parsed.presets.iter().any(|p| p.name == "Arthur Du Randt") {
        let legacy = [LEGACY_ARTHUR_LEVEL9_JSON, LEGACY_ARTHUR_LEVEL10_JSON].map(|json| {
            serde_json::from_str::<FighterPreset>(json).expect("valid legacy Arthur preset")
        });
        let current = bundled_arthur_preset();
        for preset in &mut parsed.presets {
            // Upgrade only an exact copy of an earlier bundled preset.
            if legacy.contains(preset) {
                *preset = current.clone();
            }
        }
    }
    Ok(FighterPresetCatalog::new(parsed.presets))
}

pub fn save_fighter_presets(path: &str, presets: &FighterPresetCatalog) -> Result<(), String> {
    let data = serde_json::to_string_pretty(&FighterPresetsFile {
        presets: presets.entries().to_vec(),
    })
    .map_err(|err| err.to_string())?;
    preserve_invalid_presets(path, parse_fighter_presets)?;
    write_presets(path, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_arthurs_drop_out_of_old_rosters_but_custom_fighters_survive() {
        let current = parse_fighter_presets(EMBEDDED_FIGHTER_PRESETS_JSON).unwrap();
        let retired: Vec<FighterPreset> = serde_json::from_str(RETIRED_REMARKABLE_ARTHURS).unwrap();
        assert_eq!(retired.len(), 6);
        assert!(current.entries().iter().all(|p| !p.name.starts_with("Arthur Du Randt (Remarkable")));
        let mut custom = retired[0].clone();
        custom.level += 1;
        let mut roster = current.entries().to_vec();
        roster.extend(retired);
        roster.push(custom.clone());

        let saved = serde_json::to_string(&FighterPresetsFile { presets: roster }).unwrap();
        let loaded = parse_fighter_presets(&saved).unwrap();
        assert_eq!(loaded.len(), current.len() + 1);
        assert!(&loaded.entries()[..current.len()] == current.entries());
        assert!(loaded.entries().last() == Some(&custom));
    }

    #[test]
    fn old_saved_arthur_is_upgraded_without_changing_other_or_custom_presets() {
        let legacy: serde_json::Value = serde_json::from_str(LEGACY_ARTHUR_LEVEL9_JSON).unwrap();
        let mut custom_stats = legacy.clone();
        custom_stats["strength_base"] = 19.into();
        let mut custom_talent = legacy.clone();
        custom_talent["talents"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"id":"dodge","rank":1,"weapon":null}));
        let mut renamed = legacy.clone();
        renamed["name"] = "My Arthur".into();
        let prior_level10: serde_json::Value =
            serde_json::from_str(LEGACY_ARTHUR_LEVEL10_JSON).unwrap();
        let mut custom_gear = prior_level10.clone();
        custom_gear["armor_material_tier"] = 4.into();
        let input = serde_json::json!({"presets":[legacy, prior_level10, custom_stats, custom_talent, renamed, custom_gear]});
        let loaded = parse_fighter_presets(&input.to_string()).unwrap();
        let first = &loaded.entries()[0];
        assert_eq!(first.level, 10);
        assert_eq!(first.constitution, 16);
        assert_eq!(
            (first.strength_base, first.strength_pct, first.dex_pct),
            (19, 10, 97)
        );
        assert_eq!(first.armor_material_tier, 5);
        assert_eq!(first.progression.health, "V");
        assert_eq!(
            serde_json::to_value(first).unwrap(),
            serde_json::to_value(&loaded.entries()[1]).unwrap()
        );
        for index in 2..loaded.entries().len() {
            let expected: FighterPreset =
                serde_json::from_value(input["presets"][index].clone()).unwrap();
            assert_eq!(
                serde_json::to_value(&loaded.entries()[index]).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }
    }
}
