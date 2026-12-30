/**
 * The contract every consumer of the OGT Game Progress reads: a plugin calls either engine (Rust
 * or Python) through its own backend; a host's provider is a thin adapter that answers the same
 * `SavesSource` and `AchievementsProvider`. Times are milliseconds since the epoch.
 * @packageDocumentation
 */

/** What the engine says of its list of save places (the Ludusavi Manifest kept on the device). */
export interface SavesListStatus {
  /** `ready` once a copy was downloaded; `missing` before the first download or after `clear`. */
  readonly list: "ready" | "missing";
  /** The last time the engine asked whether the list changed. */
  readonly checkedAt: number | null;
  /** The last time a new copy came. */
  readonly updatedAt: number | null;
  /** Installed games the list knows. */
  readonly known: number;
  /** Installed Steam games found on the device. */
  readonly installed: number;
  /** What the OGT folder takes on the disk. */
  readonly usedBytes: number;
  /** The ceiling for that folder. */
  readonly budgetBytes: number;
  /** Why the last check or reading failed, in English; null when it did not. */
  readonly problem: string | null;
  /** Whether a Steam folder was found in the home folder. */
  readonly steamFound: boolean;
}

/** How a refresh of the list ended. */
export type SavesListFetch = "updated" | "same" | "failed" | "skipped";

/** The status after a refresh, and what the download did. */
export interface SavesListRefresh extends SavesListStatus {
  readonly fetched: SavesListFetch;
}

/** Layer 1 and the static half of layer 2 for one game. */
export interface GameSaves {
  readonly appId: number;
  /** An app manifest names the game on this device. */
  readonly installed: boolean;
  /** The list has an entry for the game. */
  readonly known: boolean;
  /** The game has a Proton prefix, where its Windows paths were looked for. */
  readonly proton: boolean;
  /**
   * Every Steam app id the list names for the same game (a demo, an edition), this one first: the
   * group a consumer gives `identitiesFrom` of `@open-gaming-tools/game-identity`.
   */
  readonly steamIds: readonly number[];
  /** Save files found (folders counted by their files). */
  readonly files: number;
  readonly bytes: number;
  /** The newest modification among those files; null without files. */
  readonly lastSaveAt: number | null;
  /** The glob patterns that found files, for "where it came from". */
  readonly places: readonly string[];
  /** False when the search stopped at its limit of files. */
  readonly complete: boolean;
}

/** A session's first look: the game's saves and whether the session is being tracked. */
export interface SessionStart extends GameSaves {
  /** False when the game has no entry or is not installed: its session cannot be compared. */
  readonly tracking: boolean;
}

/** Layer 2: what a session changed in the game's save files, so far or at its end. */
export interface SessionSaves {
  readonly appId: number;
  /** True while the session's first look is kept (between start and end). */
  readonly tracking: boolean;
  readonly startedAt: number | null;
  /** At least one save file changed or appeared since the start. */
  readonly saved: boolean;
  /**
   * How many times a check found a newer save: at least this many saves, since two saves between
   * two checks count as one.
   */
  readonly savesSeen: number;
  readonly changedFiles: number;
  readonly addedFiles: number;
  readonly removedFiles: number;
  /** The newest of the files that changed or appeared. */
  readonly lastSaveAt: number | null;
}

/** Options of a refresh. */
export interface SavesRefreshOptions {
  /** Days between two checks; 7 by default. */
  readonly everyDays?: number;
  /** Checks now, whatever the days ("Check now"). */
  readonly force?: boolean;
}

/** Layers 1 and 2, as a consumer asks for them. */
export interface SavesSource {
  status(): Promise<SavesListStatus>;
  refresh(options?: SavesRefreshOptions): Promise<SavesListRefresh>;
  saves(appId: number): Promise<GameSaves>;
  sessionStart(appId: number): Promise<SessionStart>;
  sessionCheck(appId: number): Promise<SessionSaves>;
  sessionEnd(appId: number): Promise<SessionSaves>;
  /** Removes the copy of the list, the kept entries and the session looks. */
  clear(): Promise<SavesListStatus>;
}

/** The fields of the steam library's `AppAchievement` (0.6.0) the provider reads. */
export interface AchievementLike {
  readonly achieved: boolean;
  readonly id?: string;
  readonly name?: string;
  readonly description?: string;
  readonly image?: string;
  readonly hidden?: boolean;
  /** Seconds since the epoch, as the client gives it (milliseconds are taken too). */
  readonly unlockedAt?: number;
  readonly globalPercent?: number;
  readonly progress?: { readonly current: number; readonly min: number; readonly max: number };
}

/** Where the achievements come from: `createAppStore()` of `@open-gaming-tools/steam` 0.6.0. */
export interface AchievementsSource {
  achievements(appId: number): Promise<readonly AchievementLike[] | undefined>;
}

/** One achievement the provider chose to show. */
export interface AchievementMark {
  readonly id: string;
  readonly name?: string;
  readonly description?: string;
  readonly image?: string;
  readonly unlocked: boolean;
  /** Marked only: whether to hide its name and description is the consumer's setting. */
  readonly hidden: boolean;
  readonly unlockedAt?: number;
  readonly globalPercent?: number;
  /** From 0 to 1, for a locked one with a progress bar. */
  readonly progress?: number;
  /** `recent`: among the last unlocked; `nearest`: among the closest locked ones. */
  readonly kind: "recent" | "nearest";
}

/** A game's achievements, ready to draw. */
export interface GameAchievements {
  readonly appId: number;
  readonly unlocked: number;
  readonly total: number;
  /** The last unlocked first (newest first), then the closest locked, hidden ones at the end. */
  readonly marks: readonly AchievementMark[];
  /** The unlocked one with the lowest global percent, when the client gave percents. */
  readonly rarest?: AchievementMark;
  /** When the source was read. */
  readonly readAt: number;
}

/** How many of each kind to choose. */
export interface AchievementsChoice {
  /** The last unlocked; 3 by default. */
  readonly recent?: number;
  /** The closest locked; 3 by default. */
  readonly nearest?: number;
}

/** The achievements a consumer shows, in a card, a bar or a game's page. */
export interface AchievementsProvider {
  /** Undefined when the source could not say (no game, client not ready). */
  read(appId: number, choose?: AchievementsChoice): Promise<GameAchievements | undefined>;
}
