/**
 * OGT Game Progress: the data half of a game's progress, without UI.
 *
 * - Layers 1 and 2 (where a game keeps its saves, and what each session changed in them) run in
 *   the plugin's backend: the Rust engine in this package's `native/` folder or the Python one in
 *   its `python/` folder. `createSavesClient` reaches either through the backend.
 * - Achievements come from `@open-gaming-tools/steam` 0.6.0; `createAchievementsProvider`
 *   chooses what to show.
 * @packageDocumentation
 */
export * from "./achievements.js";
export type * from "./contract.js";
export * from "./saves.js";
