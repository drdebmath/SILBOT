# SILBOT Core Schema

Contract of `crates/silbot-core`. Both `silbot-cli` and `silbot-wasm` depend on these invariants.

## 1. Lattice Geometry (`lattice.rs`)

Integer grid coordinates `(x, y, z)` map to Hexagonal Close-Packed (HCP) world coordinates:

- `DX = 1.0`
- `DY = sqrt(3) / 2`
- `DZ = sqrt(6) / 3`
- If `y % 2 != 0`: `worldX += 0.5`
- If `z % 2 != 0`: `worldX += 0.5`, `worldY += 1 / (2 * sqrt(3))`

Default block dimensions: `width = 14`, `height = 12`, `depth = 30`.

## 2. Undulating Cavity & Solid Structure (`lattice.rs`, `structure.rs`)

At each depth slice `z`:

- `centerX = width / 2 + sin(z * 0.25) * 1.5`
- `centerY = height / 2 + cos(z * 0.2) * 1.0`
- `radius = 2.2 + sin(z * 0.4) * 0.6`

A cell `(x, y, z)` is cavity iff `x > 1`, `x < width - 2`, `y > 1`, and either `hypot(x - centerX, y - centerY) < radius` (interior tunnel) or `y > centerY && |x - centerX| < radius + 0.5 && y < height` (top shaft). All transcendentals use `libm` so native and `wasm32-unknown-unknown` agree bit-for-bit.

Solid nodes exclude cavity cells and top-shaft cells (`y > centerY && |x - centerX| < radius + 0.5`) and receive role colors in priority order:
1. `structure` (`#e2e8f0`)
2. `wall` (`#94a3b8`) if any 3x3x3 neighbor is cavity
3. `top` (`#b4a4c4`) if `y >= height - 2` (clickable for funnel placement)
4. `cutEdge` (`#8a7a9e`) if `y > centerY && |x - centerX| in [radius + 0.5, radius + 1.5]`

## 3. Randomness (`rng.rs`)

Deterministic Mulberry32 PRNG (`seed == 0` normalizes to `1`). Creating an agent draws 3 values in fixed order:
1. Channel color index (`0..5`)
2. `prefDirZ` (`+1` if `> 0.5` else `-1`)
3. `prefDirX` (`+1` if `> 0.5` else `-1`)

## 4. Agent State Machine & Push Chain (`agent.rs`, `sim.rs`)

- States: `CONTRACTED` -> `EXPANDING` -> `CONTRACTING` -> `CONTRACTED`, or `SOLIDIFIED`.
- Phase advance: `progress += (dt * 1.2) * speed_multiplier` (`5.0` while falling, `1.2` otherwise).
- At `EXPANDING` completion (`progress >= 1.0`), occupancy hands off from `(x, y, z)` to `(target_x, target_y, target_z)`.
- Auto-fill injects a particle at every funnel whenever `spawn_timer >= 0.3`, resetting `spawn_timer = 0.0`.
- Move target priority: straight down `(0, -1, 0)` -> diagonal falls `[(0,-1,1), (0,-1,-1), (1,-1,0), (-1,-1,0)]` -> top-layer trench guiding (`y >= height - 2`) -> horizontal cavity moves `[(0,0,prefZ), (0,0,-prefZ), (prefX,0,0), (-prefX,0,0)]` excluding `last_pos`.
- An idle agent with `!can_move_further` solidifies: removes itself from cavity, marks the cell as wall, clears occupancy, increments `solidified_count`, and logs a milestone every 10 solidifications.

## 5. GPU Instance Layout (`frame.rs`)

Each sphere and funnel instance packs into 15 `f32` values (60 bytes):
`[pos.x, pos.y, pos.z, quat.x, quat.y, quat.z, quat.w, scale.x, scale.y, scale.z, r, g, b, roughness, metalness]`.
