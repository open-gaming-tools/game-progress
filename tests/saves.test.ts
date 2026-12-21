import { describe, expect, it } from "vitest";
import { createSavesClient, readRefresh, readSaves, readSession } from "../src";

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
      complete: true,
    });
    expect(readRefresh({ list: "ready", fetched: "weird" })).toMatchObject({
      list: "ready",
      fetched: "failed",
    });
    expect(readSession({ saved: "yes", savesSeen: 2 }, 3)).toMatchObject({
      appId: 3,
      saved: false,
      savesSeen: 2,
    });
  });
});
