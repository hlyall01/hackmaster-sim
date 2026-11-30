//! Validated, allocation-free execution of damage expressions.
use super::{
    expected_die_with_trigger_count, penetrating_roll, penetrating_roll_trigger_set, standard_roll,
};
use rand::Rng;

#[derive(Clone, Debug)]
pub(super) struct Expression(Vec<Term>);
#[derive(Clone, Debug)]
struct Term {
    roller: Roller,
    sign: i32,
    value: Value,
}
#[derive(Clone, Copy, Debug)]
enum Roller { Standard, Penetrating, Expanded, CustomD6 }

impl Roller {
    fn sum(self, count: i32, sides: i32, rng: &mut impl Rng, triggers: Option<&[i32]>) -> i32 {
        #[inline]
        fn sum_with(count: i32, mut roll: impl FnMut() -> i32) -> i32 {
            (0..count).fold(0i32, |sum, _| sum.saturating_add(roll()))
        }
        // Constant pool sizes let the compiler remove the general count loop.
        // Each penetrating die finishes before the next die consumes any RNG.
        match (self, count, sides) {
            (Self::Penetrating, 1, 4) => return penetrating_roll(4, rng),
            (Self::Penetrating, 1, 6) => return penetrating_roll(6, rng),
            (Self::Penetrating, 3, 3) => return sum_with(3, || penetrating_roll(3, rng)),
            (Self::Penetrating, 6, 3) => return sum_with(6, || penetrating_roll(3, rng)),
            (Self::Expanded, 6, 3) => return sum_with(6, || penetrating_roll_trigger_set(3, &[2, 3], rng)),
            (Self::CustomD6, 1, 6) => return penetrating_roll_trigger_set(6, triggers.expect("compiled custom d6"), rng),
            _ => {}
        }
        match self {
            Self::Standard => sum_with(count, || standard_roll(sides, rng)),
            Self::Penetrating => sum_with(count, || penetrating_roll(sides, rng)),
            Self::Expanded => {
                let faces = [(sides - 1).max(1), sides];
                sum_with(count, || penetrating_roll_trigger_set(sides, &faces, rng))
            }
            Self::CustomD6 => {
                let faces = triggers.expect("compiled custom d6");
                sum_with(count, || penetrating_roll_trigger_set(sides, faces, rng))
            }
        }
    }
}

#[derive(Clone, Debug)]
enum Value {
    Constant(i32),
    MinimumDie { sides: i32, penetrating: bool, offset: i32, minimum: i32 },
    Dice {
        count: i32,
        sides: i32,
        penetrating: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamageExprError(pub(super) &'static str);
impl std::fmt::Display for DamageExprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for DamageExprError {}

impl Expression {
    pub(super) fn flat_modifier(&self) -> i32 {
        self.0.iter().fold(0i32, |total, term| match term.value {
            Value::Constant(value) => total.saturating_add(term.sign * value),
            _ => total,
        })
    }

    pub(super) fn with_multiplied_dice(&self, multiplier: i32) -> Self {
        let multiplier = multiplier.clamp(1, 3);
        let mut terms = Vec::new();
        for term in &self.0 {
            match &term.value {
                Value::Dice { count, sides, penetrating } => terms.push(Term {
                    roller: term.roller,
                    sign: term.sign,
                    value: Value::Dice { count: count.saturating_mul(multiplier), sides: *sides, penetrating: *penetrating },
                }),
                Value::MinimumDie { .. } => terms.extend(std::iter::repeat_n(term.clone(), multiplier as usize)),
                Value::Constant(_) => terms.push(term.clone()),
            }
        }
        Self(terms)
    }

    pub(super) fn with_added_dice(&self, dice: &[(i32, bool)]) -> Self {
        let mut expression = self.clone();
        for &(sides, penetrating) in dice {
            if let Some(term) = expression.0.iter_mut().find(|t| t.sign == 1
                && matches!(t.value, Value::Dice { sides: s, penetrating: p, .. }
                    if s == sides && p == penetrating)) {
                if let Value::Dice { count, .. } = &mut term.value { *count += 1; }
            } else {
                let roller = if penetrating { Roller::Penetrating } else { Roller::Standard };
                expression.0.push(Term { roller, sign: 1, value: Value::Dice { count: 1, sides, penetrating } });
            }
        }
        expression
    }
    pub(super) fn roll20(&self, nonpenetrating: bool, triggers: Option<&[i32]>, max_minus_one: bool) -> Result<String, DamageExprError> {
        let mut result = String::new();
        for term in &self.0 {
            if term.sign < 0 { result.push('-'); } else if !result.is_empty() { result.push('+'); }
            match term.value {
                Value::Constant(value) => result.push_str(&value.to_string()),
                Value::MinimumDie { sides, penetrating, offset, minimum } => {
                    let die = Self(vec![Term { roller: Roller::Standard, sign: 1, value: Value::Dice {
                        count: 1, sides, penetrating,
                    }}]).roll20(nonpenetrating, triggers, max_minus_one)?;
                    result.push_str(&format!("{{[[{die}{offset:+}]],{minimum}}}kh1"));
                }
                Value::Dice { count, sides, penetrating } => {
                    result.push_str(&format!("{count}d{sides}"));
                    if penetrating && !nonpenetrating {
                        result.push_str("!p");
                        let threshold = if max_minus_one { Some((sides - 1).max(1)) }
                        else if let Some(triggers) = triggers.filter(|_| sides == 6) {
                            let first = *triggers.first().ok_or(DamageExprError("Empty penetration triggers"))?;
                            if triggers.iter().copied().ne(first..=sides) {
                                return Err(DamageExprError("Roll20 cannot express this penetration trigger set"));
                            }
                            Some(first)
                        } else { None };
                        if let Some(threshold) = threshold.filter(|t| *t != sides) {
                            result.push_str(&format!(">{threshold}"));
                        }
                    }
                }
            }
        }
        Ok(if result.is_empty() { "0".into() } else { result })
    }
    pub(super) fn empty() -> Self {
        Self(Vec::new())
    }
    pub(super) fn parse(input: &str) -> Result<Self, DamageExprError> {
        // A dash is the catalog's explicit no-damage marker.
        if input == "-" {
            return Ok(Self::empty());
        }
        let mut parser = Parser {
            bytes: input.as_bytes(),
            pos: 0,
            terms: Vec::new(),
        };
        parser.expression(1, 0)?;
        if parser.pos != parser.bytes.len() {
            return Err(DamageExprError("Unexpected closing parenthesis"));
        }
        let mut expr = Self(parser.terms);
        expr.prepare_rollers(false, false);
        Ok(expr)
    }
    pub(super) fn prepare_rollers(&mut self, custom_d6: bool, expanded: bool) {
        for term in &mut self.0 {
            term.roller = match term.value {
                Value::Dice { penetrating: true, sides, .. } | Value::MinimumDie { penetrating: true, sides, .. } => {
                    if expanded { Roller::Expanded }
                    else if custom_d6 && sides == 6 { Roller::CustomD6 }
                    else { Roller::Penetrating }
                }
                _ => Roller::Standard,
            };
        }
    }

    pub(super) fn roll(&self, rng: &mut impl Rng, nonpenetrating: bool, triggers: Option<&[i32]>) -> i32 {
        let mut total = 0i32;
        for term in &self.0 {
            let roller = if nonpenetrating { Roller::Standard } else { term.roller };
            let value = match term.value {
                Value::Constant(value) => value,
                Value::MinimumDie { sides, offset, minimum, .. } =>
                    roller.sum(1, sides, rng, triggers).saturating_add(offset).max(minimum),
                Value::Dice { count, sides, .. } => roller.sum(count, sides, rng, triggers),
            };
            total = total.saturating_add(term.sign.saturating_mul(value));
        }
        total
    }
    pub(super) fn expected(
        &self,
        nonpenetrating: bool,
        triggers: Option<&[i32]>,
        max_minus_one: bool,
    ) -> f64 {
        self.0
            .iter()
            .map(|term| {
                f64::from(term.sign)
                    * match term.value {
                        Value::Constant(value) => f64::from(value),
                        Value::MinimumDie { sides, penetrating, offset, minimum } => {
                            expected_minimum_die(sides, penetrating && !nonpenetrating,
                                offset, minimum, triggers, max_minus_one)
                        }
                        Value::Dice {
                            count,
                            sides,
                            penetrating,
                        } => {
                            let trigger_count = if nonpenetrating || !penetrating {
                                0
                            } else if sides == 6 {
                                triggers.map_or(if max_minus_one { 2 } else { 1 }, <[i32]>::len)
                            } else if max_minus_one {
                                2
                            } else {
                                1
                            };
                            f64::from(count)
                                * expected_die_with_trigger_count(f64::from(sides), trigger_count)
                        }
                    }
            })
            .sum()
    }
}

fn expected_minimum_die(
    sides: i32, penetrating: bool, offset: i32, minimum: i32,
    custom_triggers: Option<&[i32]>, max_minus_one: bool,
) -> f64 {
    let expanded = [(sides - 1).max(1), sides];
    let normal = [sides];
    let triggers = if !penetrating || sides <= 1 { &[][..] }
        else if max_minus_one { &expanded[..] }
        else if sides == 6 { custom_triggers.unwrap_or(&normal) }
        else { &normal[..] };
    let triggers = if triggers.len() >= sides as usize { &[][..] } else { triggers };
    let mut expected = expected_die_with_trigger_count(f64::from(sides), triggers.len())
        + f64::from(offset);
    // Only outcomes below the floor need a correction. Penetration's tail is
    // retained analytically; this bounded distribution is computed, never sampled.
    let cutoff = minimum.saturating_sub(offset).max(1) as usize;
    let mut probabilities = vec![0.0; cutoff];
    for value in 1..cutoff {
        let mut probability = if value <= sides as usize && !triggers.contains(&(value as i32)) {
            1.0 / f64::from(sides)
        } else { 0.0 };
        for &trigger in triggers.iter().filter(|&&face| face > 1) {
            let increment = (trigger - 1) as usize;
            if increment < value {
                probability += probabilities[value - increment] / f64::from(sides);
            }
        }
        if triggers.contains(&1) { probability /= 1.0 - 1.0 / f64::from(sides); }
        probabilities[value] = probability;
        expected += (f64::from(minimum) - value as f64 - f64::from(offset)) * probability;
    }
    expected
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    terms: Vec<Term>,
}
impl Parser<'_> {
    fn expression(&mut self, outer_sign: i32, depth: usize) -> Result<(), DamageExprError> {
        if depth > 64 {
            return Err(DamageExprError("Damage expression nesting is too deep"));
        }
        let mut first = true;
        loop {
            let sign = match self.bytes.get(self.pos) {
                Some(b'+') => {
                    self.pos += 1;
                    outer_sign
                }
                Some(b'-') => {
                    self.pos += 1;
                    -outer_sign
                }
                _ if first => outer_sign,
                _ => return Err(DamageExprError("Expected '+' or '-' between damage terms")),
            };
            first = false;
            if self.bytes[self.pos..].starts_with(b"max(") {
                let value = self.minimum_die()?;
                self.terms.push(Term { roller: Roller::Standard, sign, value });
            } else if self.bytes.get(self.pos) == Some(&b'(') {
                self.pos += 1;
                self.expression(sign, depth + 1)?;
                if self.bytes.get(self.pos) != Some(&b')') {
                    return Err(DamageExprError("Unclosed parenthesis"));
                }
                self.pos += 1;
            } else {
                let count = self.number()?;
                let value = if self.bytes.get(self.pos) == Some(&b'd') {
                    self.pos += 1;
                    let sides = self.number()?.ok_or(DamageExprError("Missing die size"))?;
                    let count = count.unwrap_or(1);
                    if count > 1_000_000 {
                        return Err(DamageExprError("Too many dice in one term"));
                    }
                    if sides == 0 {
                        return Err(DamageExprError("Die size must be positive"));
                    }
                    let penetrating = self.bytes.get(self.pos) == Some(&b'p');
                    if penetrating {
                        self.pos += 1;
                    }
                    Value::Dice {
                        count,
                        sides,
                        penetrating,
                    }
                } else {
                    Value::Constant(count.ok_or(DamageExprError(
                        "Expected a number, die, or parenthesized expression",
                    ))?)
                };
                if self.terms.len() >= 4096 {
                    return Err(DamageExprError("Too many damage terms"));
                }
                self.terms.push(Term { roller: Roller::Standard, sign, value });
            }
            if self.pos == self.bytes.len() || self.bytes[self.pos] == b')' {
                return Ok(());
            }
        }
    }
    fn minimum_die(&mut self) -> Result<Value, DamageExprError> {
        self.pos += 4;
        let minimum = self.number()?.ok_or(DamageExprError("Missing damage minimum"))?;
        if self.bytes.get(self.pos) != Some(&b',') {
            return Err(DamageExprError("Expected comma after damage minimum"));
        }
        self.pos += 1;
        let count = self.number()?.unwrap_or(1);
        if count != 1 || self.bytes.get(self.pos) != Some(&b'd') {
            return Err(DamageExprError("A damage minimum applies to one die at a time"));
        }
        self.pos += 1;
        let sides = self.number()?.filter(|s| *s > 0).ok_or(DamageExprError("Missing die size"))?;
        let penetrating = self.bytes.get(self.pos) == Some(&b'p');
        if penetrating { self.pos += 1; }
        let offset = match self.bytes.get(self.pos) {
            Some(sign @ (b'+' | b'-')) => {
                let sign = if *sign == b'-' { -1 } else { 1 };
                self.pos += 1;
                sign * self.number()?.ok_or(DamageExprError("Missing die modifier"))?
            }
            _ => 0,
        };
        if self.bytes.get(self.pos) != Some(&b')') {
            return Err(DamageExprError("Unclosed single-die minimum"));
        }
        self.pos += 1;
        if minimum.saturating_sub(offset) > 10_000 || self.terms.len() >= 4096 {
            return Err(DamageExprError("Damage minimum is too large"));
        }
        Ok(Value::MinimumDie { sides, penetrating, offset, minimum })
    }
    fn number(&mut self) -> Result<Option<i32>, DamageExprError> {
        let start = self.pos;
        let mut value = 0i32;
        while let Some(ch @ b'0'..=b'9') = self.bytes.get(self.pos) {
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(i32::from(*ch - b'0')))
                .ok_or(DamageExprError("Number is too large"))?;
            self.pos += 1;
        }
        Ok((self.pos != start).then_some(value))
    }
}
