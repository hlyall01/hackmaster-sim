//! Pure rule helpers (damage, mastery, thresholds, range math).

use rand::Rng;
mod compiled;
pub use compiled::DamageExprError;
use compiled::Expression;

#[derive(Clone, Debug)]
pub struct DamageExprCache {
    expression: Expression,
    iron_variants: [std::sync::OnceLock<Box<DamageExprCache>>; 2],
    is_lower_of: bool,
    d6_penetration_triggers: Option<Vec<i32>>,
    penetrate_on_max_minus_one: bool,
}

impl DamageExprCache {
    /// Signed terms added to the whole roll. Offsets inside a minimum die stay with the die.
    pub fn flat_modifier(&self) -> i32 {
        self.expression.flat_modifier()
    }

    pub(crate) fn with_multiplied_dice(&self, multiplier: i32) -> &Self {
        let multiplier = multiplier.clamp(1, 3);
        if multiplier == 1 { return self; }
        self.iron_variants[(multiplier - 2) as usize].get_or_init(|| Box::new(Self {
            expression: self.expression.with_multiplied_dice(multiplier),
            iron_variants: Default::default(),
            is_lower_of: self.is_lower_of,
            d6_penetration_triggers: self.d6_penetration_triggers.clone(),
            penetrate_on_max_minus_one: self.penetrate_on_max_minus_one,
        }))
    }

    pub(crate) fn roll20_extra_dice(&self, nonpenetrating: bool, dice: &[(i32, bool)]) -> Result<String, DamageExprError> {
        Expression::empty().with_added_dice(dice).roll20(nonpenetrating,
            self.d6_penetration_triggers.as_deref(), self.penetrate_on_max_minus_one)
    }
    pub(crate) fn roll20_with_added_dice(&self, nonpenetrating: bool, dice: &[(i32, bool)]) -> Result<String, DamageExprError> {
        if dice.is_empty() { return self.roll20_expression(nonpenetrating); }
        let render = |expression: &Expression| expression.roll20(nonpenetrating,
            self.d6_penetration_triggers.as_deref(), self.penetrate_on_max_minus_one);
        if self.is_lower_of {
            Ok(format!("{}+{}", self.roll20_expression(nonpenetrating)?,
                render(&Expression::empty().with_added_dice(dice))?))
        } else {
            render(&self.expression.with_added_dice(dice))
        }
    }
    pub fn roll20_expression(&self, nonpenetrating: bool) -> Result<String, DamageExprError> {
        let expression = self.expression.roll20(nonpenetrating,
            self.d6_penetration_triggers.as_deref(), self.penetrate_on_max_minus_one)?;
        Ok(if self.is_lower_of {
            format!("{{[[{expression}]],[[{expression}]]}}kl1")
        } else { expression })
    }
    /// Invalid expressions evaluate to zero; data loaders should use `try_new`
    /// to report invalid editable data before starting a simulation.
    pub fn new(expr: &str) -> Self {
        Self::try_new(expr).unwrap_or_else(|_| Self {
            expression: Expression::empty(),
            iron_variants: Default::default(),
            is_lower_of: false,
            d6_penetration_triggers: None,
            penetrate_on_max_minus_one: false,
        })
    }

    pub fn try_new(expr: &str) -> Result<Self, DamageExprError> {
        let cleaned = clean_damage_expr(expr);
        Ok(Self {
            expression: Expression::parse(&cleaned)?,
            iron_variants: Default::default(),
            is_lower_of: expr.to_ascii_lowercase().contains("lower of"),
            d6_penetration_triggers: None,
            penetrate_on_max_minus_one: false,
        })
    }

    pub fn new_with_d6_penetration_triggers(expr: &str, triggers: &[i32]) -> Self {
        let mut cache = Self::new(expr);
        let mut triggers = triggers
            .iter()
            .copied()
            .filter(|roll| (1..=6).contains(roll))
            .collect::<Vec<_>>();
        triggers.sort_unstable();
        triggers.dedup();
        if !triggers.is_empty() {
            cache.expression.prepare_rollers(true, false);
            cache.d6_penetration_triggers = Some(triggers);
        }
        cache
    }

    pub fn new_with_max_minus_one_penetration(expr: &str) -> Self {
        let mut cache = Self::new(expr);
        cache.expression.prepare_rollers(false, true);
        cache.penetrate_on_max_minus_one = true;
        cache
    }

    pub fn roll(&self, rng: &mut impl Rng, nonpenetrating: bool) -> i32 {
        let a = self.expression.roll(
            rng,
            nonpenetrating,
            self.d6_penetration_triggers.as_deref(),
        );
        if self.is_lower_of {
            a.min(self.expression.roll(
                rng,
                nonpenetrating,
                self.d6_penetration_triggers.as_deref(),
                ))
        } else {
            a
        }
    }

    pub fn expected(&self, nonpenetrating: bool) -> f64 {
        self.expression.expected(
            nonpenetrating,
            self.d6_penetration_triggers.as_deref(),
            self.penetrate_on_max_minus_one,
        )
    }

    pub fn d6_penetration_triggers(&self) -> Option<&[i32]> {
        self.d6_penetration_triggers.as_deref()
    }

    pub fn penetrate_on_max_minus_one(&self) -> bool {
        self.penetrate_on_max_minus_one
    }
}

pub fn roll_damage_expr_with_detail(expr: &str, rng: &mut impl Rng) -> (i32, String) {
    roll_damage_expr_with_detail_inner(expr, rng, false)
}

pub fn roll_damage_expr_with_detail_nonpenetrating(
    expr: &str,
    rng: &mut impl Rng,
) -> (i32, String) {
    roll_damage_expr_with_detail_inner(expr, rng, true)
}

fn roll_damage_expr_with_detail_inner(
    expr: &str,
    rng: &mut impl Rng,
    nonpenetrating: bool,
) -> (i32, String) {
    if DamageExprCache::try_new(expr).is_err() {
        return (0, "[invalid damage expression]".to_string());
    }
    let lower = expr.to_ascii_lowercase();
    let is_lower_of = lower.contains("lower of");
    let cleaned = clean_damage_expr(expr);
    let cleaned = if nonpenetrating {
        cleaned.replace('p', "")
    } else {
        cleaned
    };
    if is_lower_of {
        let (a_total, a_detail) = evaluate_expression_with_detail(&cleaned, rng);
        let (b_total, b_detail) = evaluate_expression_with_detail(&cleaned, rng);
        let total = a_total.min(b_total);
        let detail = format!("lower of {} vs {}", a_detail, b_detail);
        (total, format!("[{}]", detail))
    } else {
        let (total, detail) = evaluate_expression_with_detail(&cleaned, rng);
        (total, format!("[{}]", detail))
    }
}

pub fn roll_damage_expr(expr: &str, rng: &mut impl Rng, nonpenetrating: bool) -> i32 {
    DamageExprCache::new(expr).roll(rng, nonpenetrating)
}

pub fn expected_damage_expr(expr: &str) -> f64 {
    if expr.trim().is_empty() {
        return 0.0;
    }
    DamageExprCache::new(&expr.to_ascii_lowercase()).expected(false)
}

pub fn effective_armor_value(raw: f64, armor_pen: i32) -> f64 {
    if raw < 5.0 || armor_pen <= 0 {
        return raw;
    }
    let extra = raw - 5.0;
    let reduced_extra = (extra - armor_pen as f64).max(0.0);
    5.0 + reduced_extra
}

pub fn clean_damage_expr(expr: &str) -> String {
    let first = expr.split(" and ").next().unwrap_or(expr);
    let lower = first.to_ascii_lowercase();
    let candidate = if let Some(pos) = lower.find("lower of") {
        &first[pos + "lower of".len()..]
    } else {
        first
    };
    let mut cleaned = String::new();
    for ch in candidate.chars() {
        if ch == '^' {
            break;
        }
        if ch.is_ascii_alphanumeric() || "+-(),".contains(ch) {
            cleaned.push(ch);
        }
    }
    if cleaned.is_empty() {
        "d4p".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
fn evaluate_expression(
    expr: &str,
    d6_penetration_triggers: Option<&[i32]>,
    penetrate_on_max_minus_one: bool,
    rng: &mut impl Rng,
) -> i32 {
    let mut total = 0;
    let mut idx = 0;
    let chars: Vec<char> = expr.chars().collect();
    while idx < chars.len() {
        let mut sign = 1;
        if chars[idx] == '+' {
            idx += 1;
        } else if chars[idx] == '-' {
            sign = -1;
            idx += 1;
        }

        let start = idx;
        let mut depth = 0;
        while idx < chars.len() {
            match chars[idx] {
                '(' => {
                    depth += 1;
                    idx += 1;
                }
                ')' => {
                    if depth > 0 {
                        depth -= 1;
                        idx += 1;
                    } else {
                        break;
                    }
                }
                '+' | '-' if depth == 0 => break,
                _ => idx += 1,
            }
        }

        let term = &expr[start..idx];
        if !term.is_empty() {
            let term_value = evaluate_term(
                term,
                d6_penetration_triggers,
                penetrate_on_max_minus_one,
                rng,
            );
            total += sign * term_value;
        }
    }
    total
}

#[cfg(test)]
fn expected_expression(
    expr: &str,
    d6_penetration_trigger_count: Option<usize>,
    penetrate_on_max_minus_one: bool,
) -> f64 {
    if expr.is_empty() {
        return 0.0;
    }
    let mut total = 0.0;
    let mut idx = 0;
    let chars: Vec<char> = expr.chars().collect();
    while idx < chars.len() {
        let mut sign = 1.0;
        if chars[idx] == '+' {
            idx += 1;
        } else if chars[idx] == '-' {
            sign = -1.0;
            idx += 1;
        }

        let start = idx;
        let mut depth = 0;
        while idx < chars.len() {
            match chars[idx] {
                '(' => {
                    depth += 1;
                    idx += 1;
                }
                ')' => {
                    if depth > 0 {
                        depth -= 1;
                        idx += 1;
                    } else {
                        break;
                    }
                }
                '+' | '-' if depth == 0 => break,
                _ => idx += 1,
            }
        }

        let term = &expr[start..idx];
        if !term.is_empty() {
            total += sign
                * expected_term(
                    term,
                    d6_penetration_trigger_count,
                    penetrate_on_max_minus_one,
                );
        }
    }
    total
}

#[cfg(test)]
fn evaluate_term(
    term: &str,
    d6_penetration_triggers: Option<&[i32]>,
    penetrate_on_max_minus_one: bool,
    rng: &mut impl Rng,
) -> i32 {
    let trimmed = strip_outer_parens(term);
    if let Some((minimum, body)) = single_die_minimum(trimmed) {
        return evaluate_expression(body, d6_penetration_triggers, penetrate_on_max_minus_one, rng)
            .max(minimum);
    }

    if has_top_level_operator(trimmed) {
        return evaluate_expression(
            trimmed,
            d6_penetration_triggers,
            penetrate_on_max_minus_one,
            rng,
        );
    }

    if let Some(d_pos) = trimmed.find('d') {
        let count = if d_pos == 0 {
            1
        } else {
            trimmed[..d_pos].parse::<i32>().unwrap_or(1)
        };

        let after_d = &trimmed[d_pos + 1..];
        let mut digits_end = 0;
        for ch in after_d.chars() {
            if ch.is_ascii_digit() {
                digits_end += ch.len_utf8();
            } else {
                break;
            }
        }

        let (sides_str, rest) = after_d.split_at(digits_end);
        let sides = sides_str.parse::<i32>().unwrap_or(0);
        let penetration = parse_penetration(rest, sides);

        let mut subtotal = 0;
        for _ in 0..count {
            let roll = if penetration.is_some() && penetrate_on_max_minus_one {
                penetrating_roll_trigger_set(sides, &[(sides - 1).max(1), sides], rng)
            } else if penetration.is_some() && sides == 6 && d6_penetration_triggers.is_some() {
                penetrating_roll_trigger_set(sides, d6_penetration_triggers.unwrap(), rng)
            } else {
                roll_die_with_penetration(sides, penetration, rng)
            };
            subtotal += roll;
        }
        subtotal
    } else {
        trimmed.parse::<i32>().unwrap_or(0)
    }
}

#[cfg(test)]
fn expected_term(
    term: &str,
    d6_penetration_trigger_count: Option<usize>,
    penetrate_on_max_minus_one: bool,
) -> f64 {
    let trimmed = strip_outer_parens(term);
    if single_die_minimum(trimmed).is_some() {
        let cache = if penetrate_on_max_minus_one {
            DamageExprCache::new_with_max_minus_one_penetration(trimmed)
        } else { DamageExprCache::new(trimmed) };
        return cache.expected(false);
    }

    if has_top_level_operator(trimmed) {
        return expected_expression(
            trimmed,
            d6_penetration_trigger_count,
            penetrate_on_max_minus_one,
        );
    }

    if let Some(d_pos) = trimmed.find('d') {
        let count = if d_pos == 0 {
            1.0
        } else {
            trimmed[..d_pos].parse::<f64>().unwrap_or(1.0)
        };

        let after_d = &trimmed[d_pos + 1..];
        let mut digits_end = 0;
        for ch in after_d.chars() {
            if ch.is_ascii_digit() {
                digits_end += ch.len_utf8();
            } else {
                break;
            }
        }

        let (sides_str, rest) = after_d.split_at(digits_end);
        let sides = sides_str.parse::<f64>().unwrap_or(0.0);
        let penetration = parse_penetration(rest, sides as i32);
        let trigger_count = if penetration.is_none() {
            0
        } else if sides as i32 == 6 {
            d6_penetration_trigger_count.unwrap_or(if penetrate_on_max_minus_one { 2 } else { 1 })
        } else if penetrate_on_max_minus_one {
            2
        } else {
            1
        };

        let single = expected_die_with_trigger_count(sides, trigger_count);

        count * single
    } else {
        trimmed.parse::<f64>().unwrap_or(0.0)
    }
}

pub(crate) fn evaluate_expression_with_detail(expr: &str, rng: &mut impl Rng) -> (i32, String) {
    if Expression::parse(expr).is_err() {
        return (0, "invalid damage expression".to_string());
    }
    let mut total = 0;
    let mut detail = String::new();
    let mut idx = 0;
    let chars: Vec<char> = expr.chars().collect();
    while idx < chars.len() {
        let mut sign = 1;
        let mut sign_char = '+';
        if chars[idx] == '+' {
            idx += 1;
        } else if chars[idx] == '-' {
            sign = -1;
            sign_char = '-';
            idx += 1;
        }

        let start = idx;
        let mut depth = 0;
        while idx < chars.len() {
            match chars[idx] {
                '(' => {
                    depth += 1;
                    idx += 1;
                }
                ')' => {
                    if depth > 0 {
                        depth -= 1;
                        idx += 1;
                    } else {
                        break;
                    }
                }
                '+' | '-' if depth == 0 => break,
                _ => idx += 1,
            }
        }

        let term = &expr[start..idx];
        if !term.is_empty() {
            let (term_value, term_detail) = evaluate_term_with_detail(term, rng);
            total += sign * term_value;
            if !detail.is_empty() {
                detail.push(' ');
                detail.push(sign_char);
                detail.push(' ');
            } else if sign_char == '-' {
                detail.push('-');
            }
            detail.push_str(&term_detail);
        }
    }
    (total, detail)
}

fn single_die_minimum(term: &str) -> Option<(i32, &str)> {
    let (minimum, body) = term.strip_prefix("max(")?.strip_suffix(')')?.split_once(',')?;
    Some((minimum.parse().ok()?, body))
}

fn evaluate_term_with_detail(term: &str, rng: &mut impl Rng) -> (i32, String) {
    let trimmed = strip_outer_parens(term);
    if let Some((minimum, body)) = single_die_minimum(trimmed) {
        let (raw, detail) = evaluate_expression_with_detail(body, rng);
        let result = raw.max(minimum);
        return (result, format!("max({minimum}, {detail})={result}"));
    }

    if has_top_level_operator(trimmed) {
        return evaluate_expression_with_detail(trimmed, rng);
    }

    if let Some(d_pos) = trimmed.find('d') {
        let count = if d_pos == 0 {
            1
        } else {
            trimmed[..d_pos].parse::<i32>().unwrap_or(1)
        };

        let after_d = &trimmed[d_pos + 1..];
        let mut digits_end = 0;
        for ch in after_d.chars() {
            if ch.is_ascii_digit() {
                digits_end += ch.len_utf8();
            } else {
                break;
            }
        }

        let (sides_str, rest) = after_d.split_at(digits_end);
        let sides = sides_str.parse::<i32>().unwrap_or(0);
        let penetration = parse_penetration(rest, sides);

        let mut subtotal = 0;
        let mut rolls = Vec::new();
        for _ in 0..count {
            let roll = roll_die_with_penetration(sides, penetration, rng);
            rolls.push(roll);
            subtotal += roll;
        }
        let kind = "d";
        let detail = format!(
            "{}{}{}={}",
            count,
            kind,
            sides,
            rolls
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join("+")
        );
        (subtotal, detail)
    } else {
        let value = trimmed.parse::<i32>().unwrap_or(0);
        (value, value.to_string())
    }
}

#[inline]
pub(crate) fn bounded_die(sides: i32, rng: &mut impl Rng) -> i32 {
    match sides {
        4 => rng.gen_range(1..=4), 6 => rng.gen_range(1..=6), 8 => rng.gen_range(1..=8),
        10 => rng.gen_range(1..=10), 12 => rng.gen_range(1..=12), 20 => rng.gen_range(1..=20),
        _ => rng.gen_range(1..=sides),
    }
}

pub fn penetrating_roll(sides: i32, rng: &mut impl Rng) -> i32 {
    if sides <= 1 {
        return sides.max(0);
    }
    penetrating_roll_with(sides, || bounded_die(sides, rng))
}

fn roll_die_with_penetration(sides: i32, penetration: Option<i32>, rng: &mut impl Rng) -> i32 {
    if penetration.is_some() {
        penetrating_roll(sides, rng)
    } else {
        standard_roll(sides, rng)
    }
}

fn parse_penetration(rest: &str, sides: i32) -> Option<i32> {
    if rest.starts_with('p') {
        Some(sides)
    } else {
        None
    }
}

fn expected_die_with_trigger_count(sides: f64, trigger_count: usize) -> f64 {
    if sides <= 0.0 {
        return 0.0;
    }
    let standard = (sides + 1.0) / 2.0;
    if trigger_count == 0 {
        return standard;
    }
    let penetrate_chance = (trigger_count as f64).min(sides) / sides;
    let extra_base = (sides - 1.0) / 2.0;
    if penetrate_chance >= 1.0 {
        return standard;
    }
    standard + penetrate_chance * (extra_base / (1.0 - penetrate_chance))
}

pub fn penetrating_roll_trigger_set(sides: i32, triggers: &[i32], rng: &mut impl Rng) -> i32 {
    if sides <= 1 {
        return sides.max(0);
    }
    penetrating_roll_trigger_set_with(sides, triggers, || bounded_die(sides, rng))
}

pub fn penetrating_roll_trigger_set_with(
    mut sides: i32,
    triggers: &[i32],
    mut next_roll: impl FnMut() -> i32,
) -> i32 {
    if sides <= 1 {
        return sides.max(0);
    }
    if sides < 0 {
        sides = 0;
    }
    // A trigger set covering every face can never terminate. Treat it as a
    // standard roll, matching expected_die_with_trigger_count's fallback.
    if triggers.len() >= sides as usize && (1..=sides).all(|face| triggers.contains(&face)) {
        return next_roll().clamp(1, sides);
    }
    let mut total = 0;
    let mut first = true;
    loop {
        let roll = next_roll().clamp(1, sides);
        if first {
            total += roll;
            first = false;
        } else {
            total += roll - 1;
        }
        if !triggers.contains(&roll) {
            break;
        }
    }
    total
}

pub fn penetrating_roll_with(mut sides: i32, mut next_roll: impl FnMut() -> i32) -> i32 {
    if sides <= 1 {
        return sides.max(0);
    }
    if sides < 0 {
        sides = 0;
    }
    let mut total = 0;
    let mut first = true;
    loop {
        let roll = next_roll().clamp(1, sides);
        if first {
            total += roll;
            first = false;
        } else {
            total += roll - 1;
        }
        if roll != sides {
            break;
        }
    }
    total
}

pub fn standard_roll(sides: i32, rng: &mut impl Rng) -> i32 {
    if sides <= 1 {
        return sides.max(0);
    }
    bounded_die(sides, rng)
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let bytes = s.as_bytes();
        if bytes.len() >= 2 && bytes[0] == b'(' && bytes[bytes.len() - 1] == b')' {
            let mut depth = 0;
            let mut balanced = true;
            for (i, ch) in s.chars().enumerate() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 && i != s.len() - 1 {
                            balanced = false;
                            break;
                        }
                    }
                    _ => (),
                }
            }
            if balanced && depth == 0 {
                s = &s[1..s.len() - 1];
            } else {
                break;
            }
        } else {
            break;
        }
    }
    s
}

fn has_top_level_operator(s: &str) -> bool {
    let mut depth: i32 = 0;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '+' | '-' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn fist_components_each_have_a_minimum_before_they_are_added() {
        use rand::{RngCore, SeedableRng, rngs::StdRng};
        let expression = "max(1,d4p-2)+max(1,d4p-2)";
        let cache = super::DamageExprCache::try_new(expression).unwrap();
        assert_eq!(cache.expected(false), 3.5);
        assert_eq!(cache.expected(true), 2.5);
        assert_eq!(super::DamageExprCache::new_with_max_minus_one_penetration(expression)
            .expected(false), 5.5);
        assert_eq!(cache.roll20_expression(false).unwrap(),
            "{[[1d4!p-2]],1}kh1+{[[1d4!p-2]],1}kh1");
        let mut saw_component_floor_differ_from_total_floor = false;
        for seed in 0..1000 {
            let mut expected_rng = StdRng::seed_from_u64(seed);
            let a = super::penetrating_roll(4, &mut expected_rng) - 2;
            let b = super::penetrating_roll(4, &mut expected_rng) - 2;
            let expected = a.max(1) + b.max(1);
            saw_component_floor_differ_from_total_floor |= expected != (a + b).max(2);
            let mut rng = StdRng::seed_from_u64(seed);
            assert_eq!(cache.roll(&mut rng, false), expected);
            assert_eq!(rng.next_u64(), expected_rng.next_u64());
            assert_eq!(super::roll_damage_expr_with_detail(expression,
                &mut StdRng::seed_from_u64(seed)).0, expected);
        }
        assert!(saw_component_floor_differ_from_total_floor);
    }

    #[test]
    fn malformed_expressions_are_rejected_without_hanging() {
        use rand::SeedableRng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        for expression in ["d6)", "(d6", "d6+", "()", "d0", "2dd6", "999999999999d6",
            "max(1,2d4p-2)", "max(1,d0-2)", "max(1,d4p-)", "max(1,d4p-2",
            "max(999999,d4p-2)"] {
            assert!(
                super::DamageExprCache::try_new(expression).is_err(),
                "{expression}"
            );
            assert_eq!(super::roll_damage_expr(expression, &mut rng, false), 0);
            assert_eq!(super::expected_damage_expr(expression), 0.0);
            assert_eq!(
                super::roll_damage_expr_with_detail(expression, &mut rng).0,
                0
            );
        }
        let nested = format!("{}d6{}", "(".repeat(65), ")".repeat(65));
        assert!(super::DamageExprCache::try_new(&nested).is_err());
    }

    #[test]
    fn compiled_catalog_rolls_preserve_results_and_rng_sequence() {
        use super::*;
        use rand::{RngCore, SeedableRng, rngs::StdRng};
        let catalog: serde_json::Value =
            serde_json::from_str(include_str!("../../data/sim/weapons.json")).unwrap();
        let mut expressions = vec!["-(d4p-2)+d6p".to_string(), "lower of 2d8p".to_string()];
        for weapon in catalog["weapons"].as_array().unwrap() {
            for key in ["damage", "shield_damage", "jab_special"] {
                if let Some(expr) = weapon[key].as_str() {
                    expressions.push(expr.to_owned());
                }
            }
        }
        assert!(expressions.len() > 90);
        for expr in expressions {
            for mode in 0..3 {
                let cache = match mode {
                    1 => DamageExprCache::new_with_d6_penetration_triggers(&expr, &[5, 6]),
                    2 => DamageExprCache::new_with_max_minus_one_penetration(&expr),
                    _ => DamageExprCache::try_new(&expr).unwrap(),
                };
                for nonpenetrating in [false, true] {
                    let cleaned = clean_damage_expr(&expr);
                    let cleaned = if nonpenetrating {
                        cleaned.replace('p', "")
                    } else {
                        cleaned
                    };
                    assert!(
                        (cache.expected(nonpenetrating)
                            - expected_expression(
                                &cleaned,
                                cache.d6_penetration_triggers().map(<[i32]>::len),
                                mode == 2
                            ))
                        .abs()
                            < 1e-9,
                        "{expr}"
                    );
                    for seed in 0..32 {
                        let mut old_rng = StdRng::seed_from_u64(seed);
                        let mut new_rng = old_rng.clone();
                        let mut expected = evaluate_expression(
                            &cleaned,
                            cache.d6_penetration_triggers(),
                            mode == 2,
                            &mut old_rng,
                        );
                        if cache.is_lower_of {
                            expected = expected.min(evaluate_expression(
                                &cleaned,
                                cache.d6_penetration_triggers(),
                                mode == 2,
                                &mut old_rng,
                            ));
                        }
                        assert_eq!(
                            cache.roll(&mut new_rng, nonpenetrating),
                            expected,
                            "{expr}: mode={mode} nonpenetrating={nonpenetrating} seed={seed}"
                        );
                        assert_eq!(
                            new_rng.next_u64(),
                            old_rng.next_u64(),
                            "{expr}: RNG consumption changed"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn penetration_covering_every_face_terminates() {
        assert_eq!(
            super::penetrating_roll_trigger_set_with(2, &[1, 2], || 2),
            2
        );
    }

    use super::*;

    #[test]
    fn penetrating_trigger_set_uses_exact_rolls() {
        let mut rolls = vec![5, 2].into_iter();
        let total = penetrating_roll_trigger_set_with(6, &[4, 5, 6], || rolls.next().unwrap_or(1));
        assert_eq!(total, 6);

        let mut rolls = vec![3, 6].into_iter();
        let total = penetrating_roll_trigger_set_with(6, &[4, 5, 6], || rolls.next().unwrap_or(1));
        assert_eq!(total, 3);

        let mut rolls = vec![6, 4, 1].into_iter();
        let total = penetrating_roll_trigger_set_with(6, &[4, 5, 6], || rolls.next().unwrap_or(1));
        assert_eq!(total, 9);
    }

    #[test]
    fn expected_damage_cache_respects_custom_penetration_rules() {
        let standard = DamageExprCache::new("d4");
        assert!((standard.expected(false) - 2.5).abs() < f64::EPSILON);

        let penetrating = DamageExprCache::new("d6p");
        assert!((penetrating.expected(false) - 4.0).abs() < f64::EPSILON);

        let expanded = DamageExprCache::new_with_d6_penetration_triggers("d6p", &[4, 5, 6]);
        assert!((expanded.expected(false) - 6.0).abs() < f64::EPSILON);

        let max_minus_one = DamageExprCache::new_with_max_minus_one_penetration("d6p");
        assert!((max_minus_one.expected(false) - 4.75).abs() < f64::EPSILON);
        assert!((max_minus_one.expected(true) - 3.5).abs() < f64::EPSILON);
    }
}

#[cfg(test)]
#[test]
fn specialised_die_matches_runtime_uniform_including_following_word() {
    use rand::{RngCore, SeedableRng, rngs::StdRng};
    for seed in [0, 9876, u64::MAX] {
        let mut actual = StdRng::seed_from_u64(seed);
        let mut reference = actual.clone();
        for sides in [1, 2, 3, 4, 6, 8, 10, 12, 20, 100, 1_073_741_825].into_iter().cycle().take(4096) {
            assert_eq!(bounded_die(sides, &mut actual), reference.gen_range(1..=sides));
        }
        assert_eq!(actual.next_u64(), reference.next_u64());
    }
}
