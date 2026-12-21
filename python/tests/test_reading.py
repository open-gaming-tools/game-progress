import unittest

from ogt_game_progress import manifest, vdf, yaml_subset
from ogt_game_progress.yaml_subset import ManifestFormatError

from .helpers import MANIFEST


class YamlSubsetTest(unittest.TestCase):
    def test_reads_the_manifest_form(self) -> None:
        value = yaml_subset.parse(MANIFEST)
        game = value["A Proton Game"]
        self.assertEqual(game["steam"], {"id": 1001})
        self.assertEqual(game["installDir"], {"ProtonGame": {}})
        rule = game["files"]["<winLocalAppData>/Maker/ProtonGame/Saves/*.sav"]
        self.assertEqual(rule, {"tags": ["save"], "when": [{"os": "windows", "store": "steam"}]})
        self.assertIn('An Uninstalled Game: "Quoted"', value)
        self.assertEqual(value["A Native Game"]["id"]["steamExtra"], [2002])

    def test_reads_escapes_and_plain_values(self) -> None:
        value = yaml_subset.parse('a: "tab\\tquote\\" \\u00e9"\nb: true\nc: -3\nd: two words\n')
        self.assertEqual(value, {"a": 'tab\tquote" é', "b": True, "c": -3, "d": "two words"})

    def test_reads_a_sequence_at_the_key_indent(self) -> None:
        self.assertEqual(yaml_subset.parse("a:\n- 1\n- 2\nb: x\n"), {"a": [1, 2], "b": "x"})

    def test_refuses_what_it_does_not_take(self) -> None:
        for text in ("a: &anchor 1\n", "a: |\n  text\n", "a: [1, 2]\n", 'a: "open\n'):
            with self.subTest(text=text), self.assertRaises(ManifestFormatError):
                yaml_subset.parse(text)

    def test_refuses_a_line_indented_past_its_block(self) -> None:
        with self.assertRaises(ManifestFormatError):
            yaml_subset.parse("a:\n  b: 1\n    c: 2\n")


class ManifestSelectTest(unittest.TestCase):
    def test_keeps_only_the_wanted_games(self) -> None:
        found = manifest.select(MANIFEST.splitlines(keepends=True), [1001, 2002, 9999])
        self.assertEqual(sorted(found), [1001, 2002])
        self.assertEqual(found[1001]["title"], "A Proton Game")
        self.assertEqual(found[1001]["installDirs"], ["ProtonGame"])
        self.assertEqual(found[2002]["title"], "A Native Game")
        self.assertEqual(len(found[1001]["files"]), 3)

    def test_due(self) -> None:
        day = manifest.DAY_SECONDS
        self.assertTrue(manifest.due(None, 7, 0))
        self.assertFalse(manifest.due(0, 7, 6 * day))
        self.assertTrue(manifest.due(0, 7, 7 * day))
        self.assertTrue(manifest.due(0, 0, day))


class VdfTest(unittest.TestCase):
    def test_reads_nested_blocks_comments_and_escapes(self) -> None:
        text = '"Top"\n{\n  // note\n  "Path"  "C:\\\\Games"\n  "inner" { "Key" "v" }\n}\n'
        value = vdf.parse(text)
        self.assertEqual(vdf.get(value, "top", "path"), "C:\\Games")
        self.assertEqual(vdf.get(value, "TOP", "Inner", "key"), "v")
        self.assertIsNone(vdf.get(value, "top", "missing"))

    def test_refuses_an_open_block(self) -> None:
        with self.assertRaises(vdf.VdfError):
            vdf.parse('"a" { "b" "c"')


if __name__ == "__main__":
    unittest.main()
