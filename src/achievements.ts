import type {
  AchievementLike,
  AchievementMark,
  AchievementsChoice,
  AchievementsProvider,
  AchievementsSource,
  GameAchievements,
} from "./contract.js";

const DEFAULT_RECENT = 3;
const DEFAULT_NEAREST = 3;
// A time under this is in seconds (the client's own unit); over it, already in milliseconds.
const MS_FROM = 1e12;

/** What `createAchievementsProvider` needs. */
export interface AchievementsProviderDeps {
  /** The steam library's app store (0.6.0), or anything with its `achievements`. */
  readonly source: AchievementsSource;
  /** The clock for `readAt`; `Date.now` by default. */
  readonly now?: () => number;
}

const inMs = (time: number | undefined) =>
  time === undefined || !Number.isFinite(time) ? undefined : time < MS_FROM ? time * 1000 : time;

function fraction(progress: AchievementLike["progress"]): number | undefined {
  if (!progress) return undefined;
  const span = progress.max - progress.min;
  if (!(span > 0)) return undefined;
  return Math.min(1, Math.max(0, (progress.current - progress.min) / span));
}

function markOf(a: AchievementLike, index: number, kind: AchievementMark["kind"]): AchievementMark {
  return {
    id: a.id ?? a.name ?? String(index),
    name: a.name,
    description: a.description,
    image: a.image,
    unlocked: a.achieved,
    hidden: a.hidden === true,
    unlockedAt: inMs(a.unlockedAt),
    globalPercent: a.globalPercent,
    progress: a.achieved ? undefined : fraction(a.progress),
    kind,
  };
}

const byNewest = (a: AchievementMark, b: AchievementMark) =>
  (b.unlockedAt ?? -1) - (a.unlockedAt ?? -1);

// Visible before hidden, then the furthest along, then the most common (the easiest to get).
const keyOf = (m: AchievementMark) => [m.hidden ? 0 : 1, m.progress ?? -1, m.globalPercent ?? -1];

function byNearest(a: AchievementMark, b: AchievementMark): number {
  const ka = keyOf(a);
  const kb = keyOf(b);
  return kb.map((value, i) => value - (ka[i] as number)).find((d) => d !== 0) ?? 0;
}

function rarestOf(unlocked: readonly AchievementMark[]): AchievementMark | undefined {
  const rated = unlocked.filter((m) => m.globalPercent !== undefined);
  if (rated.length === 0) return undefined;
  return rated.reduce((a, b) =>
    (b.globalPercent as number) < (a.globalPercent as number) ? b : a,
  );
}

/** The provider's choice, without the source: exported for consumers that already hold the list. */
export function chooseAchievements(
  appId: number,
  list: readonly AchievementLike[],
  readAt: number,
  choose: AchievementsChoice = {},
): GameAchievements {
  const unlocked = list.flatMap((a, i) => (a.achieved ? [markOf(a, i, "recent")] : []));
  const locked = list.flatMap((a, i) => (a.achieved ? [] : [markOf(a, i, "nearest")]));
  const recent = [...unlocked]
    .sort(byNewest)
    .slice(0, Math.max(0, choose.recent ?? DEFAULT_RECENT));
  const nearest = [...locked]
    .sort(byNearest)
    .slice(0, Math.max(0, choose.nearest ?? DEFAULT_NEAREST));
  return {
    appId,
    unlocked: unlocked.length,
    total: list.length,
    marks: [...recent, ...nearest],
    rarest: rarestOf(unlocked),
    readAt,
  };
}

/**
 * The achievements a consumer shows, from the steam library's capability. It only marks a hidden
 * achievement: hiding its name, keeping the bar after Reentry and showing the bar at all are the
 * consumer's settings.
 * @example
 * const provider = createAchievementsProvider({ source: createAppStore() });
 * const game = await provider.read(367520); // { unlocked: 12, total: 63, marks: [...] }
 */
export function createAchievementsProvider(deps: AchievementsProviderDeps): AchievementsProvider {
  const now = deps.now ?? Date.now;
  return {
    async read(appId, choose) {
      let list: readonly AchievementLike[] | undefined;
      try {
        list = await deps.source.achievements(appId);
      } catch {
        return undefined;
      }
      return list ? chooseAchievements(appId, list, now(), choose) : undefined;
    },
  };
}
