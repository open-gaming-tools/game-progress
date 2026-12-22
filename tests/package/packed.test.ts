// The packed package, installed in an empty folder, as a consumer gets it from the registry.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import ts from "typescript";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

const root = join(import.meta.dirname, "..", "..");
const folder = mkdtempSync(join(tmpdir(), "game-progress-packed-"));
const installed = join(folder, "node_modules", "@open-gaming-tools", "game-progress");

const VALUES = [
  "chooseAchievements",
  "createAchievementsProvider",
  "createSavesClient",
  "readRefresh",
  "readSaves",
  "readSession",
  "readSessionStart",
  "readStatus",
];
const TYPES = [
  "AchievementLike",
  "AchievementMark",
  "AchievementsChoice",
  "AchievementsProvider",
  "AchievementsProviderDeps",
  "AchievementsSource",
  "BackendCall",
  "GameAchievements",
  "GameSaves",
  "SavesClientOptions",
  "SavesListFetch",
  "SavesListRefresh",
  "SavesListStatus",
  "SavesRefreshOptions",
  "SavesSource",
  "SessionSaves",
  "SessionStart",
];
const PYTHON = ["engine", "folder", "manifest", "places", "signals", "steam_library", "vdf"];
const RUST = ["engine", "folder", "lib", "main", "manifest", "pattern", "places", "protocol"];
const RUST_MORE = ["signals", "steam_library", "vdf", "yaml"];

const CONSUMER = `
import { type AchievementsSource } from "@open-gaming-tools/game-progress";
import { createAchievementsProvider } from "@open-gaming-tools/game-progress";
import { createSavesClient } from "@open-gaming-tools/game-progress";

const source: AchievementsSource = { achievements: async () => [] };
const saves = createSavesClient(async () => ({}));
export const used = [createAchievementsProvider({ source }), saves.status()];
`;

// The Python engine of the package, alone, over an empty home folder.
const ENGINE = `
import json, sys, tempfile
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from ogt_game_progress import GameProgress
home = Path(tempfile.mkdtemp())
print(json.dumps(GameProgress(folder=home / "ogt", home=home).status()))
`;

const node = (args: string[]) =>
  execFileSync("node", args, { cwd: folder, encoding: "utf8", stdio: "pipe" });

function exportedNames(declarations: string): string[] {
  const program = ts.createProgram([declarations], { noEmit: true });
  const checker = program.getTypeChecker();
  const file = program.getSourceFile(declarations);
  const module = file && checker.getSymbolAtLocation(file);
  if (!module) throw new Error(`no module in ${declarations}`);
  return checker
    .getExportsOfModule(module)
    .map((symbol) => symbol.name)
    .sort();
}

function typeErrors(file: string): string[] {
  const program = ts.createProgram([file], {
    module: ts.ModuleKind.NodeNext,
    moduleResolution: ts.ModuleResolutionKind.NodeNext,
    lib: ["lib.es2022.d.ts"],
    types: [],
    strict: true,
    noEmit: true,
  });
  return ts
    .getPreEmitDiagnostics(program)
    .map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n"));
}

let packed: string[] = [];

beforeAll(() => {
  const out = execFileSync(
    "npm",
    ["pack", "--json", "--ignore-scripts", "--pack-destination", folder],
    { cwd: root, encoding: "utf8" },
  );
  const [tarball] = JSON.parse(out) as { filename: string; files: { path: string }[] }[];
  if (!tarball) throw new Error("npm pack gave nothing");
  packed = tarball.files.map((f) => f.path).sort();
  mkdirSync(installed, { recursive: true });
  const archive = join(folder, tarball.filename);
  execFileSync("tar", ["-xzf", archive, "-C", installed, "--strip-components=1"]);
  writeFileSync(join(folder, "package.json"), '{ "type": "module" }\n');
}, 60_000);

afterAll(() => rmSync(folder, { recursive: true, force: true }));

describe("the packed package", () => {
  it("holds the builds, both engines' sources and the docs, and no test or bytecode", () => {
    const dist = ["achievements", "contract", "index", "saves"].flatMap((e) =>
      ["d.ts", "js"].map((x) => `dist/${e}.${x}`),
    );
    const python = ["__init__", ...PYTHON, "yaml_subset"].map(
      (m) => `python/ogt_game_progress/${m}.py`,
    );
    const rust = [...RUST, ...RUST_MORE].map((m) => `native/src/${m}.rs`);
    const crate = ["native/Cargo.lock", "native/Cargo.toml", "native/clippy.toml"];
    const docs = ["CHANGELOG.md", "LICENSE", "NOTICE.md", "README.md"];
    const all = [...docs, ...dist, ...python, ...rust, ...crate, "package.json"];
    expect(packed).toEqual(all.sort());
  });

  it("gives its names to import", () => {
    const name = "@open-gaming-tools/game-progress";
    const imported = `console.log(JSON.stringify(Object.keys(await import("${name}")).sort()));`;
    expect(JSON.parse(node(["--input-type=module", "-e", imported]))).toEqual(VALUES);
  });

  it("declares the same names, with the types", () => {
    expect(exportedNames(join(installed, "dist", "index.d.ts"))).toEqual(
      [...VALUES, ...TYPES].sort(),
    );
  });

  it("type-checks a consumer that imports it", () => {
    writeFileSync(join(folder, "consumer.mts"), CONSUMER);
    expect(typeErrors(join(folder, "consumer.mts"))).toEqual([]);
  }, 30_000);

  it("gives the Python engine's answer from the installed files", () => {
    const python = join(installed, "python");
    const out = execFileSync("python3", ["-I", "-B", "-c", ENGINE, python], { encoding: "utf8" });
    expect(JSON.parse(out)).toMatchObject({ list: "missing", known: 0, steamFound: false });
  });
});
