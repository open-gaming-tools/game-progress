# @open-gaming-tools/game-progress

[![CI](https://github.com/open-gaming-tools/game-progress/actions/workflows/ci.yml/badge.svg)](https://github.com/open-gaming-tools/game-progress/actions/workflows/ci.yml)
[![npm version](https://img.shields.io/npm/v/@open-gaming-tools/game-progress?logo=npm&color=cb3837)](https://www.npmjs.com/package/@open-gaming-tools/game-progress)

Where an installed Steam game keeps its saves, what each play session changed in them, and which
achievements to show. Data only: no UI, no plugin settings. Saves are never opened, copied or
changed.

## Layers

| Layer | What it gives | Where it runs |
|---|---|---|
| 1. Find the saves | The save files of each installed game, from the [Ludusavi Manifest](https://github.com/mtkennerly/ludusavi-manifest); the paths for the device's system are looked for in the player's folders and, on Linux, Windows ones in the game's Proton prefix | The engine, in the plugin's backend |
| 2. Generic signals | The newest save, whether a session saved, how many saves a session made (at least), files changed, added and removed | The engine |
| Achievements | The last unlocked, the closest locked, hidden ones last, the rarest | TypeScript, in the plugin's frontend |

Layer 3 (what a save says: chapter, collectibles) is not here yet.

## Install

```bash
pnpm add @open-gaming-tools/game-progress
```

No runtime dependencies. The TypeScript side is ESM only, with its type declarations. The package
also ships the engine as a Rust crate in `native/`, built by the plugin.

## The engine

The engine reads Steam's library files and the save places of the manifest, and keeps what it
learns in one folder on the device, so two plugins can share it.

### The binary

`game-progress` answers one JSON request per line on standard input with one reply per line on
standard output, and logs on standard error:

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
the backend ends when its input does.

### The library

A backend written in Rust takes the crate by path and calls the engine directly:

```toml
[dependencies]
game-progress = { path = "node_modules/@open-gaming-tools/game-progress/native" }
```

```rust
use game_progress::GameProgress;

let mut engine = GameProgress::new(&home);
engine.sessions = Some(own_folder);    // this program's open sessions; see "The folder"
engine.refresh(7, false);              // downloads the manifest when due (ETag); see below
engine.session_start(367520);          // the session's first look
engine.session_check(367520);          // {"saved": true, "savesSeen": 1, ...}
engine.session_end(367520);            // the session's changes; the look is dropped
```

A session is compared only when its two looks saw everything, in the same places. When the search
left something out (see "What a search may open") or the list changed in between, the answer has
`"complete": false` and null in `saved` and in every count: show that as "not known", never as "did
not save".

A failed download is due again an hour later, then later each time it fails again, up to a day. The
engine keeps no timer: it tries when `refresh` is called.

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

`SavesSource` and `AchievementsProvider` are the contract. `createSavesClient` reaches the
engine through the plugin's backend. The achievements come from any source with an
`achievements(appId)` method, such as the app store of `@open-gaming-tools/steam` 0.6.0 or later.
A host without the engine answers the same contract with a thin adapter.

## What a search may open

The manifest names the places and the engine keeps the search inside the game's own: the home
folder (on Windows also the public, program data and system folders, and the player's own ones
where they were moved to), the Steam library the game is in, its install folder and its Proton
prefix. It looks first at what the client keeps of the game (`userdata/<account>/<app>/remote`),
which is in Steam's own folder whatever library the game is in. When Steam names the account signed
in, only that one is looked at, even before it has a folder. When it does not, every account is,
and the answer is `complete: false` if more than one used this Steam: the saves may be another
account's.

- A path that does not start in one of them, or that goes up a folder (`..`), is left out. So is, on
  Windows, one with a `\` or a `:` in it, which could reach another drive or the network.
- A link the path names is followed only while it stays inside them. A linked folder inside a folder
  read whole, or under a `**`, is not followed.
- A folder many programs share (the home, `~/.config`, `Documents`, the library, Steam's `config`
  and `logs`) is never read whole: the path has to name something in it. Neither are Steam's
  accounts: a path into one names the game's folder.

Only names, sizes and modification times are read. The answer is `complete: false` when the search
found something and did not look at it:

- it stopped, past 4,000 files or when it would go through too many folders and names;
- a folder has files more than eight folders down;
- a folder or a file could not be read, or is behind a folder that could not;
- a link leads to a file or a folder out of the places above, to a shared folder, or to what
  another account keeps;
- a linked folder was not followed, unless it leads to one the same path already went through.

What is not there misses nothing, nor does a link to a socket or a device, nor a path of the
manifest that is refused for naming a shared folder or one outside the game's places: the answer is
still `complete: true`, and says nothing of the files that path would give.

## The folder on the device

`open-gaming-tools/game-progress/` in the system's data folder: `$XDG_DATA_HOME` or
`~/.local/share` on Linux, `~/Library/Application Support` on macOS, `%LOCALAPPDATA%` on Windows.
Its ceiling is 32 MB; `status()` reports the use.

| What it keeps | Whose | After `clear()` |
|---|---|---|
| The compressed manifest (about 2.4 MB) and when it was checked | Every program's | Downloaded again by the next `refresh()` of any program |
| The entries of the installed games | Every program's | Read again from the manifest |
| Each open session's first look, in `sessions/` | The program that started the session | Gone: that session is not compared |

A program may clear at any time: what others lose, they get back by themselves. The open sessions
are the exception, so a program that follows sessions sets `sessions` to a folder of its own, and
its `clear()` then leaves the others' alone. Without it, the programs that share `sessions/` clear
each other's. `clear()` also removes the folders it leaves empty, `open-gaming-tools/` included when
the engine is in its default place.

`clear()` removes only the files the engine wrote, told by their names and content; its `cleared`
is false when one could not be removed, or when a file with one of those names is not the engine's.
A link with one of those names is not the engine's, and nothing is removed through it, nor when the
engine's folder is itself a link. Give the engine folders of its own all the same: it writes over a
file with the same name.

## Limits

- Saves some games keep in the Windows registry, the system's or the prefix's, are not read.
- Games added outside the store are not read (`shortcuts.vdf` is binary).
- A game's own `.ludusavi.yaml` (secondary manifest) is not read.
- `status()` tells Proton and the Linux runtimes from games by their files; another tool installed
  from Steam (a dedicated server, a mod kit) counts as a game.
- The engine finds Steam in its default folder on Linux (the Steam Deck included) and on macOS. On
  Windows it reads where Steam is from the registry, and nothing else there, then tries
  `Program Files (x86)\Steam`.
- On Windows the folders are those of the person the program runs as. Saves a program kept in
  Windows' `VirtualStore` instead of its own folder are found only when the manifest names it.
- A game's first session under Proton is not compared: its prefix is made after the first look.
- With two Steam accounts on the device, only the saves in `userdata` are told apart by account. A
  game that keeps one folder for each user in its own place, on any system, may show the save of the
  other account.
- A session counts at least the saves it saw: two saves between two checks count as one.

## Versions

The package is in `0.x`: a minor version may change the API, and the CHANGELOG says how. Bugs and
requests go to the [issues](https://github.com/open-gaming-tools/game-progress/issues).

## License

MIT. The Ludusavi Manifest is not included; see `NOTICE.md`.
