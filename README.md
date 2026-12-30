# Forgiving Void

Original, MIT-licensed pure Rust/WASM **Horizon** mod (`id = "forgiving_void"`, `side = "server"`) built for Skyblock and Android-pad friendly play.

## Features

- **Automatic void rescue**: Monitors players server-side via `Hooks::player_tick_post` and detects when they fall below the current dimension's void threshold (`min_y - 16.0`, or `-64.0` if level height is unavailable).
  - Overworld (`min_y = -64`): rescues at `y < -80.0` (well before vanilla void damage begins at `y = -128`).
  - The End / Nether (`min_y = 0`): rescues at `y < -16.0`.
- **Safe return height**: Teleports the player back above their current `X` / `Z` while preserving yaw and pitch:
  - Overworld, End, and other open dimensions: `y = 128.0` (clamped to `max_y - 8.0`).
  - The Nether (`minecraft:the_nether`): `y = 112.0` (safely below the bedrock roof at `y = 128`).
- **Fall & velocity safety**:
  - Resets fall distance via `EntityRef::reset_fall_distance`.
  - Zeros velocity via `PlayerRef::set_velocity([0.0, 0.0, 0.0])`.
  - Applies **Slow Falling** (`minecraft:slow_falling`) for 25 seconds (500 ticks) via `LivingRef::add_effect` so players can glide back onto their island without taking fall damage.
- **Void-damage safety net**: Zeroes incoming `minecraft:out_of_world` damage on players in `Hooks::living_damage_pre` so lag spikes or high downward speed cannot kill a player before rescue runs.
- **Clean feedback**: Displays an action-bar message (`"Saved from the void! Slow Falling active."`) and plays `minecraft:entity.enderman.teleport` for the rescued player only.
- **Anti-spam guard**: Tracks a short per-player rescue cooldown (10 ticks) so an unconfirmed client movement report cannot trigger repeated teleports.

## SDK & Limitations

Built against pinned Horizon SDK commit `32847fd831fbc510add5a2596e3350a8df2d0790` (`api = "0.2"`, `edition = "2024"`).

- **No server config file parsing**: Rescue thresholds and heights are compile-time constants (`VOID_BUFFER_BELOW_MIN_Y`, `DEFAULT_VOID_Y`, `RESCUE_Y`, `NETHER_RESCUE_Y`, `SLOW_FALLING_TICKS`, `RESCUE_COOLDOWN_TICKS`).
- **Pure server-side mod**: Requires no client assets and declares `side = "server"` with `capabilities = ["registries"]` (required by `cargo horizon-mod` for content mods on API `0.2`), working seamlessly for desktop and Android Horizon clients.
- **No safe-surface / world-spawn fallback**: Teleports directly above the player's current `X`/`Z` with Slow Falling rather than scanning chunks or overriding spawn beds. If a player falls far away from any Skyblock island, Slow Falling gives them time to steer or glide back.

## Build & Verify

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo horizon-mod build --wasm
cargo horizon-mod check target/horizon-mod/forgiving_void.hmod
```

## License

MIT — Copyright (c) 2026 Simopich.
