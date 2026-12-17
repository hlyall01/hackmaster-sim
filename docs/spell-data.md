# Authoring spell data

Edit `data/sim/spells.json`, then rebuild. The catalog is bundled into every
host; combat performs no filesystem reads. Use `references/` as the source for
rules and `docs/spellcasting.md` for supported arena behavior and limitations.

## Adding or tuning a spell

1. Copy a catalog entry with the closest behavior. Give it a unique `id`, name,
   descriptions, casting metadata and help for each casting policy. Omit `kind`:
   it defaults to `configured`.
2. Set `mechanics.target` (`caster` or `enemy`), `casting_ability` (`strength` or
   `constitution`), `ai_range`, `values`, and `effect`.
3. Give each numeric empowerment a globally unique `field`, editor label,
   `min: 0`, `max`, suffix, `cost_per_rank`, and nonempty `changes` array.
   Missing ranks mean zero. A rank applies all its changes and adds its cost;
   the default arena ignores EP but the explicit essence API uses those costs.
4. Set the summary template. Supported tokens are `{duration}`, `{duration_hours}`,
   `{hits}`, `{dr}`, `{range}`, `{radius}`, `{dice}`, `{projectiles}`, `{force}`,
   `{width}`, and `{speed}`.
   Summaries use the same resolved values as combat.
5. Run `cargo test --lib --bin sim_gui`, `cargo check --all-targets`, and
   `cargo build --release --bin sim_gui --target x86_64-pc-windows-gnu`.

No spell-ID registration, GUI branch, per-spell rank field, or runtime branch is
needed for combinations of the supported effects. Add a reusable effect primitive
only when the existing operations cannot express a new mechanic.

## Parameters and targeting

`values` contains `range`, `duration`, `hits`, `dr`, `radius`, `dice`, `projectiles`, `bonus`,
`force`, `width`, `speed`, and `strength`. Unused values default to zero. Distances
are feet, duration is seconds, and speed is feet per second. Strength increments
are fractional score units (100 units per base point). Each rule validates the
values it needs. Geometry and counts are bounded; costs and scaling use checked
arithmetic. Unknown fields, invalid combinations and duplicate IDs/parameter keys
are rejected when parsing. Numeric rank scaling is additive and nonnegative;
integral parameters require integral increments.

For example, an empowerment can increase both range and damage:

```json
{
  "type": "number",
  "field": "my_spell_power",
  "label": "Power",
  "min": 0,
  "max": 10,
  "suffix": " ranks",
  "cost_per_rank": 15,
  "changes": [
    { "stat": "range", "per_rank": 10 },
    { "stat": "dice", "per_rank": 1 }
  ]
}
```

`ai_range` selects `spell_range`, `weapon_reach`, `sweep_distance` (speed times
duration), or `any_enemy`. These gates govern scheduling, while effects check
their actual target/geometry again when resolving. Automatic casts during combat
predict movement through cast completion. `at_fight_start` (Use once) makes one
attempt, with self buffs eligible immediately. `as_often_as_possible` repeats
when eligible after casting, channeling, fatigue and active-effect restrictions.
The old `when_in_range` save value migrates to Use once. Casting includes the
starting second, so prediction advances `casting_seconds - 1` ticks (minimum zero).

The separate `active_at_fight_start` policy installs an effect during arena reset.
Use `casting_help.active_at_fight_start` to describe the opening behavior in the
editor. Older catalogs get generic help. Echo Strike and lasting buffs, wards,
Strength effects, summons, recovery fields, moving lines and delayed explosions
qualify. Every member of a sequence must qualify. Caster buffs ignore distance.
Other effects check the nearest living enemy at the actual opening positions,
using empowered targeting range for aimed spells and blast radius for carried
charges. A skipped effect is never queued for later casting.

## Reusable operations

| `effect.type` | Data controls |
|---|---|
| `timed_buff` | Movement defense bonus/distance, incoming damage averaging radius |
| `damage_ward` | Caster only. Positive `duration`, `hits` and `dr`. When a blow would cause a wound and the ward is stronger, spend one hit and replace the usual DR with the ward's DR. |
| `strength` | Fixed score or rolled increment, table cap, precedence, consume on attack |
| `damage` | Volley, chain, moving line or radius delivery; dice, armor, phantom damage, knockback, optional attack roll and save |
| `displace` | Caster/enemy subject, force/weight or knockback distance, direction, stopping distance, recovery and save |
| `extend_trauma` | Area/duration and optional save |
| `recovery_field` | Additional recovery seconds and save |
| `summon_melee` | Count, HP percentage, defense, virtual Strength and damage |
| `sequence` | Ordered composition of the above operations |

`delayed_radius` handles both immediate explosions (`duration: 0`) and delayed
ones. With `target: enemy`, the center is the enemy's position at cast completion;
any delayed blast stays at that point. With `target: caster`, a delayed charge
follows its carrier. Zero-delay explosions resolve immediately, including manual
casts, without waiting for a field-update tick. Blasts include allies and respect
`caster_immune`; each affected creature saves and applies its own DR.

Damage ignores worn armor by default (`armor_reduction` defaults to `false`).
Natural DR, including Tough Hide and Unbreakable, still applies to each wound.
Set `armor_reduction: true` only when the spell explicitly allows armor DR, as
Pugilism does. This uses combined armor and natural DR without counting it twice.

Damage saves select Physical, Mental or Dodge with `negate` or `half` outcomes.
Other saving effects support `negate`. The Rust schema in
`src/core/magic/effects.rs` specifies each field and validates supported target
combinations. Copy the corresponding catalog entry for a complete working example.

A sequence uses `{"type":"sequence","effects":[...]}`. Children share the
spell's resolved parameters and bound target. Each sequence allows up to 16
children and nesting up to eight levels, with at most one channelled summon.
Self and enemy operations must satisfy the same target constraints as standalone
operations. Recasting replaces that source's temporary buffs once; sibling buffs
coexist and dismiss together. Persistent fields retain their own compiled rule.

## Compatibility and boundaries

The old `exertion_ranks` save key loads into `spell_parameters`; subsequent saves
use the new name. Existing Echo Strike, Chronoblur and Streamline preset fields
remain adapters for their catalog keys. Do not reuse those reserved keys for new
spells. Generic on/off empowerments can use numeric ranks from zero to one.

Echo Strike keeps its specialized attack-event callback and existing editor
adapter; `echo_rules` owns its tuning. Its legacy `kind` is reserved. New spells
use configured effects. The engine also retains programmatic timed-buff APIs.

This schema expresses the arena's existing actions. It does not add doors,
climbing, underwater breathing, thrown-object trajectories or other environmental
systems. Their unsupported spell uses are documented in `spellcasting.md`.
