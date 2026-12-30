# @open-gaming-tools/game-progress

[![CI](https://github.com/open-gaming-tools/game-progress/actions/workflows/ci.yml/badge.svg)](https://github.com/open-gaming-tools/game-progress/actions/workflows/ci.yml)
[![npm version](https://img.shields.io/npm/v/@open-gaming-tools/game-progress?logo=npm&color=cb3837)](https://www.npmjs.com/package/@open-gaming-tools/game-progress)

Where an installed Steam game keeps its saves, what each play session changed in them, and which
achievements to show. Data only: no UI, no plugin settings. Saves are never opened, copied or
changed.

## Layers

| Layer | What it gives | Where it runs |
|---|---|---|
| 1. Find the saves | The save files of each installed game, from the [Ludusavi Manifest](https://github.com/mtkennerly/ludusavi-manifest); Windows paths are looked for in the game's Proton prefix | The engine, in the plugin's backend |
| 2. Generic signals | The newest save, whether a session saved, how many saves a session made (at least), files changed, added and removed | The engine |
| Achievements | The last unlocked, the closest locked, hidden ones last, the rarest | TypeScript, in the plugin's frontend |

Layer 3 (what a save says: chapter, collectibles) is not here yet.

## Install

```bash
pnpm add @open-gaming-tools/game-progress
```

No runtime dependencies. The TypeScript side is ESM only, with its type declarations. The package
also ships the engine twice, with the same answers and the same files on the device: in Rust
(`native/`, built by the plugin) and in Python (`python/ogt_game_progress/`, standard library only,
Python 3.11+).

## The engine

Both engines read Steam's library files and the save places of the manifest, and keep what they
learn in one folder on the device, so two plugins, or the two engines, can share it.

### In Rust

`native/` is a crate with a binary, `ogt-game-progress`, that answers one JSON request per line on
standard input with one reply per line on standard output, and logs on standard error:

```bash
RUSTFLAGS="--remap-path-prefix=$HOME=~" cargo build --release \
  --manifest-path node_modules/@open-gaming-tools/game-progress/native/Cargo.toml
```

The path prefix keeps the build machine's folders out of the binary.

```json
{"id": 1, "method": "game_progress_session_start", "args": {"app_id": 367520}}
{"id": 1, "ok": true, "result": {"appId": 367520, "tracking": true, "files": 3, "...": "..."}}
```

The methods are `game_progress_status`, `game_progress_refresh` (`every_days`, `force`),
`game_progress_saves`, `game_progress_session_start`, `game_progress_session_check`,
`game_progress_session_end` (each with `app_id`) and `game_progress_clear`. The arguments are named;
the backend ends when its input does. The crate's library gives the same engine to a backend written
in Rust (`ogt_game_progress::GameProgress`).

### In Python

```python
from ogt_game_progress import GameProgress

engine = GameProgress()            # folder: ~/.local/share/open-gaming-tools/game-progress
engine.refresh(every_days=7)       # downloads the manifest when due (ETag), keeps your games' part
engine.session_start(367520)       # the session's first look
engine.session_check(367520)       # {"saved": True, "savesSeen": 1, ...}
engine.session_end(367520)         # the session's changes; the look is dropped
```

Every answer is plain JSON with the names of `src/contract.ts`. Times are milliseconds since the
epoch.

## The TypeScript side

```ts
import { createAchievementsProvider, createSavesClient } from "@open-gaming-tools/game-progress";
import { createAppStore } from "@open-gaming-tools/steam";

const saves = createSavesClient((method, args) => backend.call(method, args)); // game_progress_*
const achievements = createAchievementsProvider({ source: createAppStore() });
const game = await achievements.read(367520, { recent: 3, nearest: 3 });
```

`SavesSource` and `AchievementsProvider` are the contract. `createSavesClient` reaches either
engine through the plugin's backend. The achievements come from any source with an
`achievements(appId)` method, such as the app store of `@open-gaming-tools/steam` 0.6.0 or later.
A host without either engine answers the same contract with a thin adapter.

## The folder on the device

`~/.local/share/open-gaming-tools/game-progress/` (or under `$XDG_DATA_HOME`), shared by every
consumer: the compressed manifest (about 2.4 MB), the entries of the installed games, and each
open session's first look. The folder's ceiling is 32 MB; `status()` reports the use.

## Limits

- Registry keys (saves some games keep in the Windows registry of the prefix) are not read.
- Games added outside the store are not read (`shortcuts.vdf` is binary).
- A game's own `.ludusavi.yaml` (secondary manifest) is not read.
- The engines work where Steam keeps its libraries in the home folder: Linux, the Steam Deck
  included.
- A session counts at least the saves it saw: two saves between two checks count as one.

## Versions

The package is in `0.x`: a minor version may change the API, and the CHANGELOG says how. Bugs and
requests go to the [issues](https://github.com/open-gaming-tools/game-progress/issues).

## License

MIT. The Ludusavi Manifest is not included; see `NOTICE.md`.
