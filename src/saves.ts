import type {
  GameSaves,
  SavesListCleared,
  SavesListFetch,
  SavesListRefresh,
  SavesListStatus,
  SavesSource,
  SessionSaves,
  SessionStart,
} from "./contract.js";

/**
 * A call to the plugin's backend: the method's name and its named arguments. On a plugin
 * platform, its call to the backend; anywhere else, whatever reaches the engine.
 */
export type BackendCall = (
  method: string,
  args: Readonly<Record<string, unknown>>,
) => Promise<unknown>;

/** Options of `createSavesClient`. */
export interface SavesClientOptions {
  /** The backend methods' common start; `game_progress_` by default. */
  readonly prefix?: string;
}

type Raw = Readonly<Record<string, unknown>>;

const FETCHES: readonly SavesListFetch[] = ["updated", "same", "failed", "skipped"];

const record = (value: unknown): Raw =>
  value !== null && typeof value === "object" ? (value as Raw) : {};
const num = (value: unknown, fallback = 0) =>
  typeof value === "number" && Number.isFinite(value) ? value : fallback;
const numOrNull = (value: unknown) =>
  typeof value === "number" && Number.isFinite(value) ? value : null;
const flag = (value: unknown) => value === true;
const text = (value: unknown) => (typeof value === "string" ? value : null);
const texts = (value: unknown) =>
  Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
const ids = (value: unknown, own: number) => {
  const listed = Array.isArray(value) ? value.filter((v): v is number => Number.isInteger(v)) : [];
  return [own, ...listed.filter((id) => id !== own)];
};

/** A status as the engine answers it; what does not read takes its empty value. */
export function readStatus(value: unknown): SavesListStatus {
  const r = record(value);
  return {
    list: r.list === "ready" ? "ready" : "missing",
    checkedAt: numOrNull(r.checkedAt),
    updatedAt: numOrNull(r.updatedAt),
    known: num(r.known),
    installed: num(r.installed),
    usedBytes: num(r.usedBytes),
    budgetBytes: num(r.budgetBytes),
    problem: text(r.problem),
    steamFound: flag(r.steamFound),
  };
}

/** A refresh as the engine answers it; an unknown `fetched` reads as `failed`. */
export function readRefresh(value: unknown): SavesListRefresh {
  const fetched = record(value).fetched as SavesListFetch;
  return { ...readStatus(value), fetched: FETCHES.includes(fetched) ? fetched : "failed" };
}

/** The status after `clear` as the engine answers it. */
export function readCleared(value: unknown): SavesListCleared {
  return { ...readStatus(value), cleared: flag(record(value).cleared) };
}

/** A game's saves as the engine answers them; `steamIds` always starts with the game's own id. */
export function readSaves(value: unknown, appId: number): GameSaves {
  const r = record(value);
  const own = num(r.appId, appId);
  return {
    appId: own,
    installed: flag(r.installed),
    known: flag(r.known),
    proton: flag(r.proton),
    steamIds: ids(r.steamIds, own),
    files: num(r.files),
    bytes: num(r.bytes),
    lastSaveAt: numOrNull(r.lastSaveAt),
    places: texts(r.places),
    complete: flag(r.complete),
  };
}

/** A session's first look as the engine answers it. */
export function readSessionStart(value: unknown, appId: number): SessionStart {
  return { ...readSaves(value, appId), tracking: flag(record(value).tracking) };
}

/** A session's changes as the engine answers them; null for each one that is not known. */
export function readSession(value: unknown, appId: number): SessionSaves {
  const r = record(value);
  const complete = flag(r.complete);
  const known = complete ? r : {};
  return {
    appId: num(r.appId, appId),
    tracking: flag(r.tracking),
    startedAt: numOrNull(r.startedAt),
    complete,
    saved: typeof known.saved === "boolean" ? known.saved : null,
    savesSeen: numOrNull(known.savesSeen),
    changedFiles: numOrNull(known.changedFiles),
    addedFiles: numOrNull(known.addedFiles),
    removedFiles: numOrNull(known.removedFiles),
    lastSaveAt: numOrNull(known.lastSaveAt),
  };
}

/**
 * Layers 1 and 2 through the plugin's backend, where the engine answers (the `game-progress`
 * binary or `game_progress::GameProgress`). Answers are read tolerantly: a field that does not
 * read takes its empty value, so an older engine never breaks the frontend.
 * @example
 * const saves = createSavesClient((method, args) => call(method, args));
 * await saves.refresh({ everyDays: 7 });
 * await saves.sessionStart(367520);
 */
export function createSavesClient(
  call: BackendCall,
  options: SavesClientOptions = {},
): SavesSource {
  const prefix = options.prefix ?? "game_progress_";
  const ask = (method: string, args: Raw = {}) => call(prefix + method, args);
  return {
    status: async () => readStatus(await ask("status")),
    refresh: async (o = {}) =>
      readRefresh(await ask("refresh", { every_days: o.everyDays ?? 7, force: o.force === true })),
    saves: async (appId) => readSaves(await ask("saves", { app_id: appId }), appId),
    sessionStart: async (appId) =>
      readSessionStart(await ask("session_start", { app_id: appId }), appId),
    sessionCheck: async (appId) =>
      readSession(await ask("session_check", { app_id: appId }), appId),
    sessionEnd: async (appId) => readSession(await ask("session_end", { app_id: appId }), appId),
    clear: async () => readCleared(await ask("clear")),
  };
}
