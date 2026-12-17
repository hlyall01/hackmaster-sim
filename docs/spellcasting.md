# Combat spells

Open **Customize → Spells**, add a spell, choose its empowerments and casting AI,
and apply the settings to reset combat. Spells are separate from Talents. EP is
ignored: no essence setup, spending, proficiency requirement, or EP-based
empowerment cap. Explicitly assigned spells are castable regardless of character level.
Casting during combat still uses casting time, components, equipment failure and fatigue.
Volatility is disabled.

## Available spells

- **Echo Strike:** level 10, somatic, 1-second cast, personal. Arms the next
  successful attack for 15 seconds; the attack echoes after 10 seconds for half
  its resolved wound, rounded down. Empowerments add duration, reduce delay
  (minimum 1 second), add echoes, and enable full damage.
- **Chronoblur:** level 4, verbal and somatic, 2-second cast, touch (the current
  casting policy targets self). Lasts 60 seconds, plus 30 seconds per duration
  empowerment. Movement in the previous second grants +4 melee defense and
  makes missile attacks treat the target as 20 feet farther away.
- **Streamline:** level 8, verbal and somatic, 5-second cast, personal field.
  Lasts 300 seconds, plus 60 seconds per duration empowerment. Radius is 30 feet,
  plus 10 feet per radius empowerment. Damage dice against targets in the field
  use their mathematical average, rounded down, before modifiers and mitigation.
  The field covers both sides. Both combat hosts use the empowered radius.
- **Stoneskin** is a level 8 personal spell with verbal and somatic components,
  a 10-second cast and no save. For one hour, Stoneskin replaces the caster's
  usual DR with DR 21 on the next blow that would cause a wound. A 24-point
  blow against DR 10 leaves a 3-point wound. Even a potential 1-point wound
  spends a blow. Equal or higher DR leaves Stoneskin intact. The base cost is 130 EP.
  Each extra blow costs 150 EP, each extra point of DR costs 25 EP and each
  extra hour costs 5 EP.

Stoneskin checks each wound separately, including shield overflow, counterattacks,
missiles and echoes. A critical hit and its extra dice count as one blow.
Misses, fully blocked blows and phantom pain leave Stoneskin intact. Eyesmite
and Quiet River bypass all DR, including Stoneskin, without spending a blow.
The combat panel shows the remaining blows, DR and time.

Old Chronoblur and Streamline talent selections are recognized and moved into
known spells. They default to **Use once** unless you select another mode.
Volfango knows Echo Strike without requiring any essence setup. Both Volfango
presets have all fatigue talents, including five ranks of Diminish Spell Fatigue.
Utility spells with no supported combat effect are omitted from the picker.

## Exertion spells

The supplied rules are preserved in `references/exertion_spells.md`. The picker
now also includes the following combat spells, with their supplied casting
metadata and amplification increments. EP remains ignored in the editor.

| Spell | Arena behavior |
|---|---|
| Feat of Strength | Self: 18/00 Strength until the next attack attempt (including a miss) or expiry; strength/duration amplification. |
| Boost Strength | Self: roll d6 once at completion, increase Strength for three hours; duration amplification. |
| Aggravate Pain | At the selected enemy's completion position, extend existing trauma for all creatures in the empowered radius; Mental saves negate. |
| Sweeping Agony | A forward-moving line, centered initially on the caster and perpendicular to the enemy direction; 3d10p phantom damage triggers trauma without HP loss. Ignores the caster and creatures already traumatized. Tracks crossings and hits each creature once. |
| Repel | Physical save negates; push the selected enemy away by force/weight feet. Weight is editable under Casting conditions; zero defaults to 200 lb. |
| Missile | Volley the selected enemy; each projectile deals d4p+1 as its own simultaneous wound. No attack or save; bypasses mundane armor. |
| Bash Face | Attack using base attack skill plus spell amplification against d20p-4. A hit deals empowered d6p damage, reduced by natural DR but not worn armor, and applies normal knockback/recovery. |
| Stay Down | Stationary area centered on the selected enemy at completion. Knockdown recovery takes an additional second and its final second requires a Physical save. |
| Impaling Missile | Start at the selected enemy, then choose the nearest living enemy within a 45-degree turn and remaining path length. Each additional target loses one rolled d4p+1 damage component. No attack or save; bypasses mundane armor. |
| Kinetic Overload | Charge a carried object, then detonate its fuse in a 10-foot radius at the carrier's position, including the caster/allies. One explosion roll, Dodge halves, natural DR applies; worn armor is bypassed. |
| Pugilism | Channel for the empowered duration; use Unarmed mastery and the supplied virtual fist damage. Retarget within range when necessary. Nearby melee opponents can attack the fists when the caster is beyond weapon reach. Each hand has ceil(max HP/10); reflected wounds are capped at remaining hand HP. One remaining fist halves the virtual Strength modifier. |
| Forceful Charge | Move toward the nearest enemy using the knockback distance of an empowered 100-damage impact, stopping before overlapping them. Causes no HP damage; normal knockback recovery applies. |

Spell wounds normally bypass worn armor but still apply natural DR, including
Tough Hide (+1) and the Fighter's Unbreakable (+1 more). Each missile or echo is
a separate wound for this reduction. Pugilism explicitly allows armor DR; its
combined DR already includes natural protection, which is counted only once.

Touch buffs target self. Missile volleys a single enemy. Sweeping Agony uses the
forward sweep; rotating it is not a separate control. Forceful Charge moves
toward the enemy. Targets are chosen deterministically by distance and actor
index; targeted casts retain their target through completion. Failed range
checks never teleport an effect onto another enemy.

Strength effects use the character's underlying Strength and the existing
fractional ability table. Feat of Strength temporarily overrides Boost Strength;
it does not add a second replacement score. The sustained boost resumes after
the one-action effect discharges. Neither rewrites the saved character sheet.
Effective Strength is currently capped at a base score of 25, the end of the
repository table; its fractional score is preserved.

The one-foot grid rounds Repel movement down to complete tiles; pushes smaller
than one tile do not move a creature. Impaling Missile has no obstacles to test
in the current open arena. Pugilism uses remote attack/defense and damage, not
physical weapon-style reactions or critical tables. Spell attacks and reflected
fist wounds are included in damage-source statistics and the spell event log.

Unsupported uses are explicit rather than selectable spells with no effect:

- **Springing, Wall Walk:** no jumping, elevation, or climbable terrain.
- **Tireless Run:** no overland endurance/exhaustion, eating, or resting system.
- **Endure Elements, Skin Breathe:** no ambient temperature, elemental damage
  categories, submersion, or harmful-gas encounters.
- **Break Portal:** no portals, locks, or Bar Portal/Lock encounters.
- **Fracture:** equipment has no complete object-weight/magical-item and
  fracture-on-next-impact lifecycle; it is omitted from the picker.
- Repel's weapon penalty/object projectiles, Kinetic Overload's throwing/impact
  discharge, Stay Down's crawling, and noncombat Feats of Strength are not
  modeled. Kinetic Overload currently detonates its carried object on the fuse.
- Essence gain from Forceful Charge remains outside the editor's EP-free model.

## AI choices, per spell

- **Use as much as possible:** repeat when eligible and predicted movement puts
  an enemy in range at completion. Active buffs, fields and channels are not
  refreshed. Echo Strike makes its first attempt at the first legal opening,
  regardless of range; only subsequent attempts require predicted weapon reach.
  Discharged echoes continue independently.
- **Use once:** make one attempt. Targeted spells start when predicted movement
  puts the enemy in range at completion; self buffs cast at the first legal
  opening. Failure, interruption or cancellation still uses that attempt.
- **Manual:** use the cast button in the live combat panel. An offensive spell
  targets the nearest enemy and checks actual range on completion.
- **Active at the beginning of the fight** puts a lasting effect in play before
  the first action. It starts with the full duration and selected empowerments.
  Setup costs no combat time, EP, fatigue or weapon recovery and skips component
  and equipment failure checks. Pugilism still requires ongoing channeling.
  Expired, discharged and dismissed effects stay off until the next reset
  unless you cast them manually.

Echo Strike, Chronoblur, Streamline, Stoneskin, Feat of Strength and Boost Strength
can start active at any distance. Boost Strength rolls once per fight at setup.
Other starting effects require a living enemy in range at the opening positions.
Stay Down centers on the nearest enemy and Pugilism starts channeling against
the nearest enemy in reach. Sweeping Agony checks its full travel distance.
Kinetic Overload checks its blast radius and starts with the full fuse.
If nobody is in range, the effect is skipped for that fight with no automatic retry.

Automatic casts during combat predict the target's position when casting finishes.
Selected range amplification is included. Repeating self buffs use weapon reach;
forward Sweeping Agony uses its sweep distance, and Forceful Charge can move
toward any living enemy. The former **Cast when in range** option is now merged
into **Use once**.

Prediction uses a private copy of arena movement, including casting's walking
limit, immobilization/fatigue, ranged approach/retreat, and grid rounding. It does not advance live time or consume the live RNG. It does not
predict future attack reactions, new enemy spell choices, or damage/displacement;
actual range is checked again at completion. This is timing assistance, not a
guaranteed hit (attack rolls and saves still apply).

All spells default to **Use once**. Saved `when_useful` and `when_in_range` values deserialize as
`at_fight_start` (Use once) when the simulator loads it; opening the editor
is not required for migration.

All AI uses the character's selected empowerments. Temporary restrictions are
reconsidered without repeated rejection messages. Unused spells get priority
before repeats so one repeating spell cannot prevent another spell's opening.
The simulator runtime owns these decisions.

## Casting and talents

Somatic components must remain possible throughout casting; verbal components
are checked at completion. Casting/channelling uses d8p defense and permits only
walking, unless the relevant talent changes the restriction. Equipment failure
is 0/25/50/75% for no/light/moderate/heavy encumbrance, plus one 25-point penalty
for heavy armor or a shield; Combat Casting subtracts 25 percentage points.

Casting includes the starting second: a 1-second spell started on second 10
finishes on second 10; a 3-second spell finishes on second 12.

Completed-spell fatigue starts the following second and lasts 5 + casting time
seconds, reduced by Diminish Spell Fatigue ranks. Default fatigue is -6 defense,
no attacks/casting, half movement without running/sprinting, -30% skill checks,
and doubled other-action time. Weapon recovery normally begins when fatigue
ends. Cancelling before combat time advances has no fatigue or weapon recovery
penalty. Once time has advanced, voluntary cancellation gives five seconds of
fatigue.

All thirteen supplied magic talents remain in Talents with their BP costs,
prerequisites, and rank limits. Mitigate improves fatigue defense and movement;
Decimate removes the other penalties and starts weapon recovery at cast
completion; Eliminate removes completed-spell fatigue but still resets weapon
recovery. Silent/Still Casting waive their components. Focus and resistance
bonuses apply to the new opposed Physical, Mental, and Dodge saves.
General skill checks are not resolved by the combat engines, but fatigue's
skill/action penalties are exposed for future action systems.

## Echo details and assumptions

Misses and shield blocks do not discharge Echo Strike; successful direct hits,
including reactions and hits reduced to zero damage, do. Each echo makes a new
opposed attack roll, bypasses worn armor but applies natural DR to each echo,
and uses the recorded wound rather
than rerolling damage. Magical Prescience/Precognition remain effective. Echoes
do not cause knockback, duplicate critical effects, recursively trigger Echo
Strike, reset weapon timers, or grant weapon mastery credit.

Additional echoes use successive delay intervals. Defense bonuses are +0, +2,
+4 within a cast, resetting for the next cast. Discharged echoes survive buff
expiry, movement, and caster death by default. Existing saved life/range
restrictions remain supported. Dead targets are skipped without retargeting.
Dismissal removes both armed and pending echoes. Combat waits for pending echoes
that can affect a living target, subject to existing host timeouts.

## Extending and testing

`data/sim/spells.json` owns spell identity, casting metadata, targeting, effect
rules, base parameters, empowerment costs/scaling, editor fields and text.
It is bundled at build time and parsed once; rebuild after editing it.
All twelve Exertion spells, Chronoblur, Streamline and Stoneskin use the same
reusable effect interpreter. Adding a spell made from existing effects needs
only a catalog entry, without a new Rust enum variant or spell-ID branch.
See [Authoring spell data](spell-data.md) for the schema and extension workflow.

The GUI renders catalog fields. `SpellCatalogEntry::resolve_values` is shared
by runtime compilation and editor summaries. `MagicLoadout::spell_parameters`
stores arbitrary empowerment keys; legacy preset fields remain compatible.
`SpellRequest` retains the compiled catalog definition throughout casting and
persistent effects, so later resolution uses the same validated parameters.

`core::magic::effects` defines the data schema; `core::sim::spell_effects`
compiles effects; `core::sim::engine::spell_effect_engine` handles targeting,
movement prediction and reusable arena operations. Echo Strike retains its
existing attack-event hook, with its tuning in `echo_rules` data.
The optional essence rules API remains available for rule tests and explicit
programmatic callers; the spell editor does not enable it.

Run `cargo test --lib --bin sim_gui` and `cargo check --all-targets`.
Tests cover EP-free casting, empowerments,
AI scheduling/recasting, migration, preset persistence, components, fatigue,
talents, deterministic echoes, and radius coverage in the simulator.

Contract tests also execute renamed spells with no runtime registration, change
damage/armor/ranks through JSON, compose effects, customize summons, and reject
malformed definitions and colliding parameter keys.
