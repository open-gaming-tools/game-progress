import { describe, expect, it } from "vitest";
import { createSavesClient, readCleared, readRefresh, readSaves, readSession } from "../src";

describe("createSavesClient", () => {
  it("calls the backend's methods with named arguments", async () => {
    const calls: [string, unknown][] = [];
    const saves = createSavesClient(async (method, args) => {
      calls.push([method, args]);
      return { appId: 620, tracking: true, files: 2, lastSaveAt: 5 };
    });
    await saves.refresh({ force: true });
    await saves.sessionStart(620);
    await saves.sessionEnd(620);
    expect(calls).toEqual([
      ["game_progress_refresh", { every_days: 7, force: true }],
      ["game_progress_session_start", { app_id: 620 }],
      ["game_progress_session_end", { app_id: 620 }],
    ]);
  });

  it("takes another prefix", async () => {
    const seen: string[] = [];
    const saves = createSavesClient(
      async (method) => {
        seen.push(method);
        return {};
      },
      { prefix: "gp_" },
    );
    await saves.status();
    expect(seen).toEqual(["gp_status"]);
  });
});

describe("reading answers", () => {
  it("fills what an older or broken engine leaves out", () => {
    expect(readSaves(null, 9)).toEqual({
      appId: 9,
      installed: false,
      known: false,
      proton: false,
      steamIds: [9],
      files: 0,
      bytes: 0,
      lastSaveAt: null,
      places: [],
      complete: false,
    });
    expect(readRefresh({ list: "ready", fetched: "weird" })).toMatchObject({
      list: "ready",
      fetched: "failed",
    });
  });

  it("claims nothing of a session that was not compared", () => {
    const changes = { changedFiles: 1, addedFiles: 2, removedFiles: 3, lastSaveAt: 5 };
    const answer = { startedAt: 1, saved: true, savesSeen: 2, ...changes };
    const nothing = {
      saved: null,
      savesSeen: null,
      changedFiles: null,
      addedFiles: null,
      removedFiles: null,
      lastSaveAt: null,
    };
    expect(readSession(answer, 3)).toMatchObject({ appId: 3, startedAt: 1, ...nothing });
    expect(readSession({ ...answer, complete: true }, 3)).toMatchObject(answer);
  });

  it("says whether a clear left something", () => {
    expect(readCleared({ list: "missing", cleared: true }).cleared).toBe(true);
    expect(readCleared({ list: "missing" }).cleared).toBe(false);
  });
});
