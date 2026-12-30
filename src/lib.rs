//! Forgiving Void (`MIT`, pure `horizon-mod-api`).
//!
//! Server-side void rescue mod designed for Skyblock and Android-pad friendly play:
//! - Detects when a living player falls below the dimension's void threshold.
//! - Teleports them safely above their X/Z with preserved rotation.
//! - Resets fall distance, zeroes velocity, and applies Slow Falling.
//! - Zeroes incoming `minecraft:out_of_world` player damage as a safety net.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    ActiveEffect, Hooks, HostSide, LevelRandomHost, LivingDamagePreEvent, PlayerTickPostEvent,
    SoundSource, Text,
};

/// Fallback void Y threshold when a level does not report its height.
pub const DEFAULT_VOID_Y: f64 = -64.0;

/// Distance below a dimension's `min_y` before rescuing the player.
///
/// In the Overworld (`min_y = -64`), rescue triggers at `y < -80.0`, which is
/// well above vanilla void damage (`min_y - 64 = -128`). In the End/Nether
/// (`min_y = 0`), rescue triggers at `y < -16.0`.
pub const VOID_BUFFER_BELOW_MIN_Y: f64 = 16.0;

/// Default rescue altitude for open dimensions (Overworld, End, custom).
pub const RESCUE_Y: f64 = 128.0;

/// Rescue altitude in `minecraft:the_nether`, safely beneath the bedrock roof.
pub const NETHER_RESCUE_Y: f64 = 112.0;

/// Minimum clearance kept below a dimension's `max_y` ceiling.
pub const CEILING_CLEARANCE: f64 = 8.0;

/// Duration of Slow Falling applied on rescue (25 seconds at 20 TPS).
pub const SLOW_FALLING_TICKS: i32 = 20 * 25;

/// Minimum ticks between rescues for the same player to prevent spam while a
/// client confirms the teleport packet.
pub const RESCUE_COOLDOWN_TICKS: u64 = 10;

/// Sound played only to the rescued player.
pub const RESCUE_SOUND: &str = "minecraft:entity.enderman.teleport";

/// Action-bar notification shown to the rescued player.
pub const RESCUE_MESSAGE: &str = "Saved from the void! Slow Falling active.";

/// Compute the void rescue Y threshold for a dimension from `LevelRef::height`.
pub fn void_threshold(level_height: Option<(i32, i32)>) -> f64 {
    match level_height {
        Some((min_y, _height)) => min_y as f64 - VOID_BUFFER_BELOW_MIN_Y,
        None => DEFAULT_VOID_Y,
    }
}

/// Compute the safe rescue Y altitude for a dimension, clamped below its ceiling.
pub fn rescue_height(dimension: Option<&str>, level_height: Option<(i32, i32)>) -> f64 {
    let base = match dimension {
        Some("minecraft:the_nether") | Some("the_nether") => NETHER_RESCUE_Y,
        _ => RESCUE_Y,
    };
    match level_height {
        Some((min_y, height)) if height > 0 => {
            let max_safe = (min_y + height) as f64 - CEILING_CLEARANCE;
            let min_safe = min_y as f64 + 1.0;
            base.clamp(min_safe.min(max_safe), max_safe)
        }
        _ => base,
    }
}

/// Return whether a player at `y` should be rescued from the void.
pub fn should_rescue(y: f64, is_alive: bool, level_height: Option<(i32, i32)>) -> bool {
    is_alive && y.is_finite() && y < void_threshold(level_height)
}

/// Return whether the given entity type id represents a player.
pub fn is_player_kind(kind: &str) -> bool {
    kind == "minecraft:player" || kind == "player"
}

/// Return whether the given damage type id represents void damage.
pub fn is_void_damage(damage_type: &str) -> bool {
    damage_type == "minecraft:out_of_world" || damage_type == "out_of_world"
}

/// Return whether enough ticks have elapsed since a player's previous rescue.
pub fn can_rescue_now(last_rescue_tick: Option<u64>, current_tick: u64) -> bool {
    match last_rescue_tick {
        Some(prev) => current_tick.saturating_sub(prev) >= RESCUE_COOLDOWN_TICKS,
        None => true,
    }
}

#[derive(Default)]
struct RescueTracker {
    player_ticks: HashMap<u128, u64>,
    last_rescue_tick: HashMap<u128, u64>,
}

impl RescueTracker {
    fn next_tick(&mut self, uuid: u128) -> u64 {
        let entry = self.player_ticks.entry(uuid).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    }

    fn allowed_to_rescue(&self, uuid: u128, current_tick: u64) -> bool {
        can_rescue_now(self.last_rescue_tick.get(&uuid).copied(), current_tick)
    }

    fn record_rescue(&mut self, uuid: u128, current_tick: u64) {
        self.last_rescue_tick.insert(uuid, current_tick);
    }
}

#[derive(Default)]
pub struct ForgivingVoid {
    tracker: Mutex<RescueTracker>,
}

#[mod_api::horizon_mod]
impl Hooks for ForgivingVoid {
    fn player_tick_post(&self, host: HostSide<'_>, event: &mut PlayerTickPostEvent) {
        let HostSide::Server(server) = host else {
            return;
        };

        let player = event.player;
        let uuid = player.uuid();
        let current_tick = self
            .tracker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .next_tick(uuid);

        let entity = player.entity();
        let is_alive = entity.is_alive(server).unwrap_or(true);
        let Some(pos) = entity.position(server) else {
            return;
        };
        let level_height = player.level(server).and_then(|level| level.height(server));

        if !should_rescue(pos[1], is_alive, level_height) {
            return;
        }

        {
            let tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
            if !tracker.allowed_to_rescue(uuid, current_tick) {
                return;
            }
        }

        let dimension = player.dimension(server).map(|id| id.to_string());
        let target_y = rescue_height(dimension.as_deref(), level_height);
        let target = [pos[0], target_y, pos[2]];
        let rotation = entity.rotation(server);

        if !entity.teleport_to(server, target, rotation) {
            return;
        }

        self.tracker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record_rescue(uuid, current_tick);

        let _ = entity.reset_fall_distance(server);
        let _ = player.set_velocity(server, [0.0, 0.0, 0.0]);

        if let (Some(effect_key), Some(living)) = (
            server.effect_key("minecraft:slow_falling"),
            server.living(entity),
        ) {
            let slow_falling =
                ActiveEffect::new(effect_key, SLOW_FALLING_TICKS, 0, false, true, true);
            let _ = living.add_effect(server, &slow_falling);
        }

        let _ = player.action_bar(server, Text::literal(RESCUE_MESSAGE));
        let _ = player.play_sound(server, RESCUE_SOUND, SoundSource::Players, 0.8, 1.2);
    }

    fn living_damage_pre(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut LivingDamagePreEvent<'_>,
    ) {
        if is_player_kind(event.kind) && is_void_damage(event.source.damage_type) {
            event.container.set_new_damage(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn void_threshold_respects_dimension_height() {
        assert_eq!(void_threshold(Some((-64, 384))), -80.0);
        assert_eq!(void_threshold(Some((0, 256))), -16.0);
        assert_eq!(void_threshold(None), DEFAULT_VOID_Y);
    }

    #[test]
    fn rescue_height_handles_dimensions_and_clamping() {
        assert_eq!(
            rescue_height(Some("minecraft:overworld"), Some((-64, 384))),
            128.0
        );
        assert_eq!(
            rescue_height(Some("minecraft:the_end"), Some((0, 256))),
            128.0
        );
        assert_eq!(
            rescue_height(Some("minecraft:the_nether"), Some((0, 256))),
            112.0
        );
        assert_eq!(
            rescue_height(Some("custom:low_dim"), Some((0, 64))),
            56.0
        );
        assert_eq!(rescue_height(None, None), RESCUE_Y);
    }

    #[test]
    fn should_rescue_checks_alive_finite_and_threshold() {
        let overworld = Some((-64, 384));
        assert!(should_rescue(-80.1, true, overworld));
        assert!(!should_rescue(-80.0, true, overworld));
        assert!(!should_rescue(-64.0, true, overworld));
        assert!(!should_rescue(-100.0, false, overworld));
        assert!(!should_rescue(f64::NAN, true, overworld));
        assert!(!should_rescue(f64::NEG_INFINITY, true, overworld));

        let end = Some((0, 256));
        assert!(should_rescue(-17.0, true, end));
        assert!(!should_rescue(-5.0, true, end));
    }

    #[test]
    fn void_damage_and_player_kind_match_namespaced_and_bare() {
        assert!(is_player_kind("minecraft:player"));
        assert!(is_player_kind("player"));
        assert!(!is_player_kind("minecraft:zombie"));

        assert!(is_void_damage("minecraft:out_of_world"));
        assert!(is_void_damage("out_of_world"));
        assert!(!is_void_damage("minecraft:fall"));
    }

    #[test]
    fn rescue_cooldown_prevents_immediate_retrigger() {
        assert!(can_rescue_now(None, 1));
        assert!(!can_rescue_now(Some(10), 10));
        assert!(!can_rescue_now(Some(10), 19));
        assert!(can_rescue_now(Some(10), 20));
    }

    #[test]
    fn tracker_counts_ticks_and_enforces_cooldown_per_player() {
        let mut tracker = RescueTracker::default();
        let p1 = 1u128;
        let p2 = 2u128;

        let t1 = tracker.next_tick(p1);
        assert_eq!(t1, 1);
        assert!(tracker.allowed_to_rescue(p1, t1));
        tracker.record_rescue(p1, t1);

        assert!(!tracker.allowed_to_rescue(p1, t1 + 1));
        let t2 = tracker.next_tick(p2);
        assert!(tracker.allowed_to_rescue(p2, t2));

        let mut last = t1;
        for _ in 0..RESCUE_COOLDOWN_TICKS {
            last = tracker.next_tick(p1);
        }
        assert!(tracker.allowed_to_rescue(p1, last));
    }
}
