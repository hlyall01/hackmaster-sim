use super::Combatant;
use crate::core::rules::penetrating_roll;
use rand::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssassinationEffect {
    Silenced(i32),
    Unconscious(i32),
    BleedingOut,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BleedOut {
    #[default]
    None,
    Bleeding {
        seconds_until_check: u8,
    },
    Stable,
    Dead,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AssassinationState {
    pub silenced_seconds: i32,
    pub unconscious_seconds: i32,
    pub bleed_out: BleedOut,
}

impl Combatant {
    pub(crate) fn can_speak(&self) -> bool {
        !self.magic.loadout.silenced
            && self.state.assassination.silenced_seconds == 0
            && self.state.assassination.unconscious_seconds == 0
    }

    pub(crate) fn apply_assassination(
        &mut self,
        margin: i32,
        trauma_seconds: i32,
        rng: &mut impl Rng,
    ) -> Option<AssassinationEffect> {
        let state = &mut self.state.assassination;
        if margin < 5 {
            return None;
        }
        state.silenced_seconds = state.silenced_seconds.max(trauma_seconds);
        if margin >= 15 && !self.sheet.vitals.infinite_hp {
            // The talent explicitly starts dying checks even at exactly zero HP.
            self.state.hp = 0;
            state.bleed_out = BleedOut::Bleeding {
                seconds_until_check: 10,
            };
            Some(AssassinationEffect::BleedingOut)
        } else if margin >= 10 {
            let seconds = penetrating_roll(6, rng) * 60;
            state.unconscious_seconds = state.unconscious_seconds.max(seconds);
            self.state.trauma_remaining_seconds = self.state.trauma_remaining_seconds.max(seconds);
            Some(AssassinationEffect::Unconscious(seconds))
        } else {
            Some(AssassinationEffect::Silenced(trauma_seconds))
        }
    }

    pub(crate) fn tick_assassination(&mut self, rng: &mut impl Rng) {
        let state = &mut self.state.assassination;
        if state.silenced_seconds == 0
            && state.unconscious_seconds == 0
            && !matches!(state.bleed_out, BleedOut::Bleeding { .. })
        {
            return;
        }
        state.silenced_seconds = (state.silenced_seconds - 1).max(0);
        state.unconscious_seconds = (state.unconscious_seconds - 1).max(0);
        let BleedOut::Bleeding {
            seconds_until_check,
        } = &mut state.bleed_out
        else {
            return;
        };
        if self.state.hp > 0 {
            state.bleed_out = BleedOut::None;
            return;
        }
        *seconds_until_check -= 1;
        if *seconds_until_check > 0 {
            return;
        }
        *seconds_until_check = 10;
        // Player's Handbook pp. 222–223. Natural 1 is a critical failure.
        let con = i32::from(self.sheet.vitals.constitution);
        let roll = penetrating_roll(20, rng);
        let margin = roll + con + self.state.hp - (penetrating_roll(20, rng) + 11);
        if roll == 1 {
            self.state.hp -= 2;
        } else if margin >= 10 {
            state.bleed_out = BleedOut::Stable;
        } else if margin <= 0 {
            self.state.hp -= 1;
        }
        if self.state.hp < -(con / 2) {
            state.bleed_out = BleedOut::Dead;
        }
    }
}
