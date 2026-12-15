"""Conservative source inventory: ownership is not behavioral proof."""

from pathlib import Path
import tempfile
import unittest

import c_completeness as c


def row(symbol="top", name="ENTRY", coverage="partial", classification="matched"):
    return {
        "id": name,
        "c_ref": "reborn:source/test.c#" + symbol,
        "classification": classification,
        "coverage": coverage,
    }


class CInventory(unittest.TestCase):
    def test_false_calls_prototypes_strings_and_comments(self):
        source = """
int prototype(void);
static void *run(int (*callback)(void)) {
    const char *s = "not_a_function(void) {";
    // ignored(void) {
    if (callback()) { return 0; }
    return 0;
}
__attribute__((used)) int after(void) { return 0; }
"""
        defs = c._definitions(source)
        self.assertEqual([(d.name, d.line) for d in defs], [("run", 3), ("after", 9)])
        self.assertNotIn("not_a_function", defs[0].body)

    def test_alternate_signatures_do_not_hide_next_function(self):
        source = """
#if PLATFORM
static int valid(unsigned x) {
#else
static int valid(char x) {
#endif
    return x;
}
int later(void) { return 1; }
"""
        self.assertEqual([d.name for d in c._definitions(source)], ["valid", "later"])

    def test_token_paste_callbacks_expanded_at_use(self):
        source = "#define SLOT(n) \\\nstatic int read##n(void) { return n; }\nSLOT(0)\nSLOT(1)\n"
        self.assertEqual([(d.name, d.line) for d in c._definitions(source)], [("read0", 3), ("read1", 4)])

    def test_different_branches_preserve_both_definitions(self):
        source = "#if X\nint x(void) {return 0;}\n#else\nint x(void) {return 1;}\n#endif\n"
        self.assertEqual([d.line for d in c._definitions(source)], [2, 4])

    def test_unbalanced_body_does_not_silently_hide_remaining_definitions(self):
        with self.assertRaisesRegex(ValueError, "top"):
            c._definitions("void top(void) {\nvoid next(void) {}")

    def test_owner_locality_and_ambiguous_helpers(self):
        file = "channel/channelapp/source/test.c"
        source = """
void top(void) { shared(); }
void another(void) { shared(); }
void shared(void) { leaf(); }
void leaf(void) { shared(); }
void orphan(void) { }
"""
        definitions = {file: c._definitions(source), "sdk/other.c": c._definitions("void leaf(void) {}")}
        direct, owners, via = c._owned_functions(definitions, [row(), row("another", "TWO")], [])
        self.assertEqual(len(direct), 2)
        self.assertEqual(len(owners), 4)
        self.assertEqual(owners[file, 5, "leaf"], {"ENTRY", "TWO"})
        self.assertEqual(via[file, 5, "leaf"], (file, 4, "shared"))
        self.assertNotIn((file, 6, "orphan"), owners)
        self.assertNotIn(("sdk/other.c", 1, "leaf"), owners)

    def test_anchor_rejects_variable_expressions_and_nonreborn_scope(self):
        self.assertIsNone(c._anchor("scope:description#name"))
        self.assertIsNone(c._anchor("libogc:source/test.c#top"))
        self.assertIsNone(c._anchor("source/test.c#r->top"))
        self.assertEqual(c._anchor("reborn-sdk:mii/a.c#static int load(void)"), ("sdk/mii/a.c", "load"))

    def test_conditionals_detect_new_flags_not_just_curated_list(self):
        flags = c._conditionals("""
#ifndef T_H
#define T_H
// #if GHOST
#if defined(DEBUG_APP) && \\
    defined(NEW_BRANCH)
#elif __has_include(<ogc/lib.h>)
#endif
#endif
""")
        self.assertEqual(set(flags), {"DEBUG_APP", "NEW_BRANCH", "__has_include"})
        self.assertNotIn("NEW_BRANCH", c.CONDITIONAL_REVIEW)

    def test_scan_never_turns_mapping_into_behavior_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "channel/channelapp/source"
            source.mkdir(parents=True)
            (source / "test.c").write_text(
                "void top(void) { helper(); }\nvoid helper(void) {}\nvoid orphan(void) {}\n"
                "#ifdef UNKNOWN_MODE\n#endif\n"
            )
            (source / "test.h").write_text("static inline void inline_orphan(void) {}\n")
            (source / "test.S").write_text("#if OTHER_ASM\n#endif\n")
            rows = [row(coverage="blocked")]
            summary = c.scan_reborn(root, rows)
            self.assertEqual(summary["unreviewed_functions"], 2)
            self.assertEqual(summary["function_counts"]["missing"], 2)
            self.assertEqual(summary["contracts_mapped_to_rust"], 0)
            self.assertEqual(summary["unreviewed_conditional_paths"], ["OTHER_ASM", "UNKNOWN_MODE"])
            report = c.render_c_coverage(summary, "test")
            self.assertIn("inline_orphan:1", report)
            self.assertIn("orphan:3", report)
            self.assertIn("test.S", report)
            self.assertEqual(report, c.render_c_coverage(c.scan_reborn(root, rows), "test"))

    def test_new_sdk_call_reopens_exclusion(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "channel/channelapp/source"
            source.mkdir(parents=True)
            sdk = root / "sdk/mii"
            sdk.mkdir(parents=True)
            (sdk / "miifx.c").write_text("int mii_fx_playing(void) { return 0; }\n")
            (source / "test.c").write_text("void top(void) { }\n")
            self.assertEqual(c.scan_reborn(root, [row()])["unreviewed_functions"], 0)
            (source / "test.c").write_text("void top(void) { mii_fx_playing(); }\n")
            self.assertEqual(c.scan_reborn(root, [row()])["unreviewed_functions"], 1)


if __name__ == "__main__":
    unittest.main()
