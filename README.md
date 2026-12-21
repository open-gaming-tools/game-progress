# @open-gaming-tools/game-progress

Where an installed Steam game keeps its saves, what each play session changed in them, and which
achievements to show. Data only: no UI, no plugin settings. Saves are never opened, copied or
changed.

## Layers

| Layer | What it gives | Where it runs |
|---|---|---|
| 1. Find the saves | The save files of each installed game, from the [Ludusavi Manifest](https://github.com/mtkennerly/ludusavi-manifest); Windows paths are looked for in the game's Proton prefix | Python engine, in the plugin's backend |
| 2. Generic signals | The newest save, whether a session saved, how many saves a session made (at least), files changed, added and removed | Python engine |
| Achievements | The last unlocked, the closest locked, hidden ones last, the rarest; from `@open-gaming-tools/steam` 0.6.0 | TypeScript, in the plugin's frontend |

Layer 3 (what a save says: chapter, collectibles) is not here yet.

## The Python engine

The npm package ships the engine in `python/ogt_game_progress/`. Standard library only (Python
3.11+), so it runs in a plugin platform's Python without installing anything. A plugin embeds it in its
backend and calls it:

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

`SavesSource` and `AchievementsProvider` are the contract. A host that cannot run the engine (the
ShelvesHub, later) answers the same contract with a thin adapter.

## The folder on the device

`~/.local/share/open-gaming-tools/game-progress/` (or under `$XDG_DATA_HOME`), shared by every
consumer: the compressed manifest (about 2.4 MB), the entries of the installed games, and each
running session's first look. The plan's ceiling is 32 MB; `status()` reports the use.

## Not read yet

- Registry keys (saves some games keep in the Windows registry of the prefix).
- Games added outside the store (`shortcuts.vdf` is binary).
- A game's own `.ludusavi.yaml` (secondary manifest).

## Licence

MIT. The Ludusavi Manifest is not included; see `NOTICE.md`.
