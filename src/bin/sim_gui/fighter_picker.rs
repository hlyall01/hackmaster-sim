use super::*;
use hackmaster_sim::ui_widgets::{clear_select_search, searchable_select_styled};

#[derive(serde::Deserialize)]
pub(super) struct OnlineCharacter {
    pub id: String,
    pub name: String,
    pub is_mine: bool,
}

#[derive(Default, serde::Deserialize)]
pub(super) struct Roster {
    pub busy: bool,
    pub characters: Vec<OnlineCharacter>,
    pub loaded_id: String,
    pub loaded_name: String,
    pub can_save: bool,
    #[cfg(target_arch = "wasm32")]
    pub signed_in: bool,
    #[cfg(target_arch = "wasm32")]
    pub guest: bool,
    #[cfg(target_arch = "wasm32")]
    pub login_expired: bool,
    #[cfg(target_arch = "wasm32")]
    pub status: String,
    #[cfg(target_arch = "wasm32")]
    pub dirty: bool,
}

#[derive(Clone, PartialEq)]
enum Choice {
    Local(Option<FighterPresetId>),
    Online(String),
}

#[cfg(target_arch = "wasm32")]
pub(super) use super::cloud::snapshot;
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn snapshot(_: usize) -> Roster {
    Roster::default()
}

fn action(slot: usize, action: &str, id: &str) {
    #[cfg(target_arch = "wasm32")]
    cloud::action(slot, action, id);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (slot, action, id);
}

pub(super) fn detach(slot: usize) {
    action(slot, "detach", "");
}

fn tint(mine: bool) -> Color32 {
    if mine {
        Color32::from_rgb(39, 83, 58)
    } else {
        Color32::from_rgb(40, 66, 102)
    }
}

const WIDTH: f32 = 120.0;
const GLOBE: &str = "  🌐";

fn caption(ui: &egui::Ui, name: &str, suffix: &str) -> String {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let color = ui.visuals().text_color();
    let suffix_width = ui
        .painter()
        .layout_no_wrap(suffix.into(), font.clone(), color)
        .size()
        .x;
    let mut job = egui::text::LayoutJob::simple_singleline(name.into(), font, color);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.max_width = WIDTH
        - 2.0 * ui.spacing().button_padding.x
        - ui.spacing().icon_spacing
        - ui.spacing().icon_width
        - suffix_width
        - 1.0;
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let mut text: String = galley
        .rows
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.chr))
        .collect();
    text.push_str(suffix);
    text
}

/// Only a local choice is applied synchronously. An online choice is bound after the server load succeeds.
pub(super) fn show(
    ui: &mut egui::Ui,
    slot: usize,
    local: Option<FighterPresetId>,
    presets: &FighterPresetCatalog,
    roster: &Roster,
) -> Option<Option<FighterPresetId>> {
    let loaded = roster.characters.iter().find(|r| r.id == roster.loaded_id);
    let online = !roster.loaded_id.is_empty();
    let (name, mut choice) = if online {
        (
            loaded.map_or(roster.loaded_name.as_str(), |r| &r.name),
            Choice::Online(roster.loaded_id.clone()),
        )
    } else {
        (
            local
                .and_then(|id| presets.get(id))
                .map_or("None", |p| &p.name),
            Choice::Local(local),
        )
    };
    let label = caption(ui, name, if online { GLOBE } else { "" });
    let online_rows = [true, false].into_iter().flat_map(|mine| {
        roster
            .characters
            .iter()
            .filter(move |r| r.is_mine == mine)
            .map(|r| {
                (
                    Choice::Online(r.id.clone()),
                    format!("{}{GLOBE}", r.name),
                    true,
                    Some((
                        tint(r.is_mine),
                        if r.is_mine {
                            "Your online character"
                        } else {
                            "Party member"
                        },
                    )),
                )
            })
    });
    let local_rows = presets.entries().iter().enumerate().map(|(i, p)| {
        (
            Choice::Local(presets.id_from_index(i)),
            p.name.clone(),
            true,
            None,
        )
    });
    let id = ("fighter_picker", slot);
    let rows = std::iter::once((Choice::Local(None), "None".into(), true, None))
        .chain(online_rows)
        .chain(local_rows);
    if searchable_select_styled(
        ui,
        id,
        label,
        &mut choice,
        rows,
        Some((
            WIDTH,
            online.then(|| tint(loaded.is_some_and(|r| r.is_mine))),
        )),
    ) {
        clear_select_search(ui, id);
        match choice {
            Choice::Online(id) => action(slot, "load", &id),
            Choice::Local(id) if online || id != local => return Some(id),
            _ => {}
        }
    }
    None
}

pub(super) fn save_space(ui: &mut egui::Ui, slot: usize, roster: &Roster) {
    ui.allocate_ui(egui::vec2(42.0, ui.spacing().interact_size.y), |ui| {
        ui.set_min_width(42.0);
        if roster.can_save
            && roster
                .characters
                .iter()
                .any(|r| r.id == roster.loaded_id && r.is_mine)
        {
            if ui
                .add_enabled(!roster.busy, egui::Button::new("Save"))
                .on_hover_text("Save this character online")
                .clicked()
            {
                action(slot, "save-owned", &roster.loaded_id);
            }
        }
    });
}
