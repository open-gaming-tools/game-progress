import { describe, expect, it } from "vitest";
import { type AchievementLike, chooseAchievements, createAchievementsProvider } from "../src";

const list: AchievementLike[] = [
  { id: "a", name: "First", achieved: true, unlockedAt: 1_700_000_000, globalPercent: 80 },
  { id: "b", name: "Second", achieved: true, unlockedAt: 1_700_000_500, globalPercent: 4.2 },
  { id: "c", name: "Third", achieved: true, unlockedAt: 1_700_000_900, globalPercent: 30 },
  { id: "d", name: "Old", achieved: true, unlockedAt: 1_600_000_000 },
  {
    id: "e",
    name: "Half",
    achieved: false,
    progress: { current: 5, min: 0, max: 10 },
    globalPercent: 20,
  },
  { id: "f", name: "Common", achieved: false, globalPercent: 60 },
  { id: "g", name: "Secret", achieved: false, hidden: true, globalPercent: 90 },
  { id: "h", name: "Rare", achieved: false, globalPercent: 1 },
];

describe("chooseAchievements", () => {
  it("takes the 3 last unlocked, newest first, then the closest locked", () => {
    const game = chooseAchievements(620, list, 42);
    expect(game.unlocked).toBe(4);
    expect(game.total).toBe(8);
    expect(game.marks.map((m) => m.id)).toEqual(["c", "b", "a", "e", "f", "h"]);
    expect(game.marks[0]).toMatchObject({
      kind: "recent",
      unlocked: true,
      unlockedAt: 1_700_000_900_000,
    });
    expect(game.marks[3]).toMatchObject({ kind: "nearest", progress: 0.5 });
    expect(game.readAt).toBe(42);
  });

  it("puts hidden ones last and only marks them", () => {
    const game = chooseAchievements(620, list, 0, { recent: 0, nearest: 10 });
    expect(game.marks.map((m) => m.id)).toEqual(["e", "f", "h", "g"]);
    expect(game.marks[3]).toMatchObject({ hidden: true, name: "Secret" });
  });

  it("names the rarest unlocked one", () => {
    expect(chooseAchievements(620, list, 0).rarest?.id).toBe("b");
    expect(chooseAchievements(1, [{ achieved: true }], 0).rarest).toBeUndefined();
  });

  it("keeps an id for achievements without one and a game without achievements", () => {
    expect(chooseAchievements(1, [{ achieved: false }], 0).marks[0]?.id).toBe("0");
    expect(chooseAchievements(1, [], 0)).toMatchObject({ unlocked: 0, total: 0, marks: [] });
  });

  it("takes times that are already in milliseconds", () => {
    const game = chooseAchievements(1, [{ achieved: true, unlockedAt: 1_700_000_000_000 }], 0);
    expect(game.marks[0]?.unlockedAt).toBe(1_700_000_000_000);
  });
});

describe("createAchievementsProvider", () => {
  it("reads the source and stamps the time", async () => {
    const provider = createAchievementsProvider({
      source: { achievements: async () => list },
      now: () => 7,
    });
    expect(await provider.read(620, { recent: 1, nearest: 1 })).toMatchObject({
      readAt: 7,
      marks: [{ id: "c" }, { id: "e" }],
    });
  });

  it("says nothing when the source cannot", async () => {
    const empty = createAchievementsProvider({ source: { achievements: async () => undefined } });
    const broken = createAchievementsProvider({
      source: {
        achievements: async () => {
          throw new Error("client not ready");
        },
      },
    });
    expect(await empty.read(1)).toBeUndefined();
    expect(await broken.read(1)).toBeUndefined();
  });
});
