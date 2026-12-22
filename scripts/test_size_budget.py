#!/usr/bin/env python3
"""Small stdlib-only self-tests for scripts/size-budget.py fixtures."""

from __future__ import annotations

import importlib.util
import io
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent
FIXTURES = ROOT / "fixtures"
sys.dont_write_bytecode = True


def load_checker():
    spec = importlib.util.spec_from_file_location("size_budget", ROOT / "size-budget.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def load_guard():
    spec = importlib.util.spec_from_file_location(
        "check_architecture", ROOT / "check_architecture.py"
    )
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


CHECKER = load_checker()


def write_source(root: Path, relative: str, text: str) -> Path:
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def run_main(argv: list[str], env: dict[str, str] | None = None):
    stdout = io.StringIO()
    stderr = io.StringIO()
    clean_env = {
        key: value
        for key, value in os.environ.items()
        if key != "GITHUB_STEP_SUMMARY"
    }
    if env:
        clean_env.update(env)
    with mock.patch.dict(os.environ, clean_env, clear=True):
        with redirect_stdout(stdout), redirect_stderr(stderr):
            status = CHECKER.main(argv)
    return status, stdout.getvalue(), stderr.getvalue()


def long_const_lines(count: int = CHECKER.FILE_LINES_BUDGET + 1) -> str:
    return "".join(f"const C{index}: u32 = {index};\n" for index in range(count))


def long_function_text(name: str = "huge") -> str:
    body = "".join(
        "    let _ = 1;\n" for _ in range(CHECKER.FUNCTION_LINES_BUDGET)
    )
    return f"pub(crate) fn {name}() -> u32 {{\n{body}    0\n}}\n"


def function_text(name: str, args: int, body_lines: int = 1) -> str:
    parameters = ", ".join(f"arg{index}: u32" for index in range(args))
    body = "".join("    let _ = 1;\n" for _ in range(body_lines))
    return f"pub(crate) fn {name}({parameters}) -> u32 {{\n{body}    0\n}}\n"


class SizeBudgetFixtureTests(unittest.TestCase):
    def test_comments_strings_and_cfg_test_are_ignored(self):
        measure = CHECKER.measure_file(FIXTURES, FIXTURES / "clean.rs")
        self.assertEqual(measure.lines, 6)
        self.assertEqual([(f.name, f.lines, f.args) for f in measure.functions], [("greeting", 6, 1)])

    def test_long_function_exceeds_budget(self):
        measure = CHECKER.measure_file(FIXTURES, FIXTURES / "long_function.rs")
        function = measure.functions[0]
        self.assertEqual(function.name, "oversized")
        self.assertGreater(function.lines, CHECKER.FUNCTION_LINES_BUDGET)
        self.assertEqual(function.args, 1)

    def test_many_args_counts_receiver_and_ignores_cfg_test(self):
        measure = CHECKER.measure_file(FIXTURES, FIXTURES / "many_args.rs")
        self.assertEqual([(f.name, f.args) for f in measure.functions], [("many", 6)])

    def test_external_cfg_test_module_file_counts_as_zero_production(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            module = root / "src" / "thing" / "fixture_tests.rs"
            module.parent.mkdir(parents=True)
            module.write_text(
                "pub(crate) fn long_production_like() -> u32 {\n"
                "    let value = 1;\n"
                "    value\n"
                "}\n",
                encoding="utf-8",
            )
            (root / "src" / "thing.rs").write_text(
                '#[cfg(all(test, feature = "x"))]\n'
                "#[allow(dead_code)]\n"
                "pub(crate) mod fixture_tests;\n",
                encoding="utf-8",
            )
            measure = CHECKER.measure_file(root, module)
            self.assertEqual(measure.path, "src/thing/fixture_tests.rs")
            self.assertEqual(measure.lines, 0)
            self.assertEqual(measure.functions, [])

            production = root / "src" / "thing" / "worker.rs"
            production.write_text("pub(crate) fn work() -> u32 {\n    1\n}\n", encoding="utf-8")
            with (root / "src" / "thing.rs").open("a", encoding="utf-8") as handle:
                handle.write("mod worker;\n")
            prod_measure = CHECKER.measure_file(root, production)
            self.assertGreater(prod_measure.lines, 0)
            self.assertEqual([f.name for f in prod_measure.functions], ["work"])

    def test_workspace_member_sources_are_scanned(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel in (
                "src/lib.rs",
                "tests/cli.rs",
                "build.rs",
                "crates/playr-vistora/src/lib.rs",
                "crates/playr-vistora/tests/ui.rs",
                "crates/playr-vistora/build.rs",
                "crates/other/src/lib.rs",
            ):
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("fn main() {}\n", encoding="utf-8")
            files = {path.relative_to(root).as_posix() for path in CHECKER.rust_files(root)}
            self.assertEqual(
                files,
                {
                    "src/lib.rs",
                    "tests/cli.rs",
                    "build.rs",
                    "crates/playr-vistora/src/lib.rs",
                    "crates/playr-vistora/tests/ui.rs",
                    "crates/playr-vistora/build.rs",
                    "crates/other/src/lib.rs",
                },
            )

    def test_declaration_helpers_support_feature_and_path_attributes(self):
        text = (
            "// mod fake_comment;\n"
            'const TEXT: &str = "mod fake_string;";\n'
            '#[cfg(all(test, feature = "x"))]\n'
            '#[path = "other.rs"]\n'
            "pub(crate) mod alpha;\n"
            '#[cfg(feature = "vistora-tests")]\n'
            "mod beta;\n"
            "mod gamma;\n"
        )
        declarations = CHECKER.external_module_declarations(
            text, test_features=("vistora-tests",)
        )
        self.assertEqual(
            [(item.name, item.path_attr, item.test_only) for item in declarations],
            [
                ("alpha", "other.rs", True),
                ("beta", None, True),
                ("gamma", None, False),
            ],
        )
        default_declarations = CHECKER.external_module_declarations(text)
        self.assertFalse(
            {item.name: item.test_only for item in default_declarations}["beta"]
        )

    def test_feature_only_sibling_module_counts_as_zero_production(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/app.rs",
                'mod worker;\n#[cfg(feature = "vistora-tests")]\nmod feature_hook;\n',
            )
            write_source(
                root,
                "src/app/feature_hook.rs",
                "pub(crate) fn long_feature_hook() -> u32 {\n"
                "    let value = 1;\n"
                "    value\n"
                "}\n",
            )
            write_source(
                root,
                "src/app/worker.rs",
                "pub(crate) fn work() -> u32 {\n    1\n}\n",
            )
            measure = CHECKER.measure_file(root, root / "src/app/feature_hook.rs")
            self.assertEqual(measure.lines, 0)
            self.assertEqual(measure.functions, [])
            tree = {item.path: item for item in CHECKER.measure_tree(root)}
            self.assertEqual(tree["src/app/feature_hook.rs"].lines, 0)
            self.assertEqual(tree["src/app/feature_hook.rs"].functions, [])
            self.assertGreater(tree["src/app/worker.rs"].lines, 0)

    def test_nested_child_inherits_test_only_parent_status(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/app.rs",
                '#[cfg(feature = "vistora-tests")]\nmod hook;\n',
            )
            write_source(root, "src/app/hook.rs", "mod child;\n")
            write_source(
                root,
                "src/app/hook/child.rs",
                "pub(crate) fn child_helper() -> u32 {\n    1\n}\n",
            )
            child = CHECKER.measure_file(root, root / "src/app/hook/child.rs")
            self.assertEqual(child.lines, 0)
            self.assertEqual(child.functions, [])

    def test_path_attributed_feature_only_module_counts_as_zero_production(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/app.rs",
                '#[cfg(feature = "vistora-tests")]\n'
                '#[path = "seams/test_seam.rs"]\n'
                "pub(crate) mod test_serve;\n",
            )
            write_source(
                root,
                "src/seams/test_seam.rs",
                "pub(crate) fn seam_helper() -> u32 {\n    1\n}\n",
            )
            measure = CHECKER.measure_file(root, root / "src/seams/test_seam.rs")
            self.assertEqual(measure.path, "src/seams/test_seam.rs")
            self.assertEqual(measure.lines, 0)
            self.assertEqual(measure.functions, [])

    def test_similar_named_production_sibling_stays_measured(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/app.rs",
                "mod worker;\n"
                '#[cfg(feature = "vistora-tests")]\n'
                '#[path = "feature_support/test_support.rs"]\n'
                "mod test_support;\n",
            )
            write_source(
                root,
                "src/app/worker.rs",
                "pub(crate) fn work() -> u32 {\n    1\n}\n",
            )
            write_source(
                root,
                "src/app/test_support.rs",
                "pub(crate) fn production_like() -> u32 {\n    1\n}\n",
            )
            write_source(
                root,
                "src/feature_support/test_support.rs",
                "pub(crate) fn feature_only() -> u32 {\n    1\n}\n",
            )
            production = CHECKER.measure_file(root, root / "src/app/test_support.rs")
            self.assertGreater(production.lines, 0)
            self.assertEqual([f.name for f in production.functions], ["production_like"])
            worker = CHECKER.measure_file(root, root / "src/app/worker.rs")
            self.assertGreater(worker.lines, 0)
            feature_only = CHECKER.measure_file(
                root, root / "src/feature_support/test_support.rs"
            )
            self.assertEqual(feature_only.lines, 0)
            self.assertEqual(feature_only.functions, [])

    def test_default_declarations_and_strip_for_measure_unchanged(self):
        self.assertEqual(CHECKER.TEST_FEATURES, ("vistora-tests",))
        text = (
            '#[cfg(feature = "vistora-tests")]\n'
            "mod feature_hook;\n"
            "#[cfg(test)]\n"
            "mod unit_tests;\n"
            "#[cfg(test)]\n"
            "mod inline_tests {\n"
            "    fn hidden() {\n"
            "        let _ = 1;\n"
            "    }\n"
            "}\n"
            'const MARKER: &str = "mod fake;";\n'
        )
        default_declarations = CHECKER.external_module_declarations(text)
        self.assertEqual(
            [(item.name, item.path_attr, item.test_only) for item in default_declarations],
            [("feature_hook", None, False), ("unit_tests", None, True)],
        )
        feature_declarations = CHECKER.external_module_declarations(
            text, test_features=CHECKER.TEST_FEATURES
        )
        self.assertEqual([item.test_only for item in feature_declarations], [True, True])
        sanitized = CHECKER.strip_for_measure(text)
        self.assertIn("mod feature_hook;", sanitized)
        self.assertIn("mod unit_tests;", sanitized)
        self.assertNotIn("hidden", sanitized)
        self.assertNotIn("fake", sanitized)
        self.assertEqual(len(sanitized.splitlines()), len(text.splitlines()))

    def measure_inline(self, text: str):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = write_source(root, "src/lib.rs", text)
            return CHECKER.measure_file(root, path)

    def test_inline_test_only_modules_and_items_do_not_count(self):
        text = (
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    fn unit_helper() {}\n"
            "}\n"
            "\n"
            "/// Test-only surface.\n"
            "#[doc(hidden)]\n"
            '#[cfg(feature = "vistora-tests")]\n'
            "pub mod test_api {\n"
            "    pub fn test_invalidate_tmdb_key_cache() {}\n"
            "}\n"
            "\n"
            '#[cfg(all(test, feature = "vistora-tests"))]\n'
            "pub(crate) mod all_tests {\n"
            "    fn combined_helper() {}\n"
            "}\n"
            "\n"
            '#[cfg(any(test, feature = "vistora-tests"))]\n'
            "pub(crate) fn ensure_tls_provider_for_test() {\n"
            "    let _ = 1;\n"
            "}\n"
            "\n"
            "mod outer {\n"
            "    pub(crate) fn before() -> u32 {\n"
            "        1\n"
            "    }\n"
            '    #[expect(dead_code, reason = "nested test seam")]\n'
            "    #[cfg(test)]\n"
            "    pub(crate) mod nested_tests {\n"
            "        fn hidden_nested() {}\n"
            "    }\n"
            '    #[cfg(feature = "vistora-tests")]\n'
            "    pub(crate) fn feature_seam() {\n"
            "        let _ = 1;\n"
            "    }\n"
            "    pub(crate) fn after() -> u32 {\n"
            "        2\n"
            "    }\n"
            "}\n"
        )
        measure = self.measure_inline(text)
        self.assertEqual(measure.lines, 8)
        self.assertEqual(
            [(item.name, item.lines, item.args) for item in measure.functions],
            [("before", 3, 0), ("after", 3, 0)],
        )
        sanitized = CHECKER.strip_for_measure(text)
        self.assertEqual(len(sanitized.splitlines()), len(text.splitlines()))
        self.assertNotIn("hidden_nested", sanitized)
        self.assertNotIn("test_invalidate_tmdb_key_cache", sanitized)

    def test_feature_only_top_level_item_is_zero_production(self):
        text = '#[cfg(feature = "vistora-tests")]\nfn seam() {}\n'
        measure = self.measure_inline(text)
        self.assertEqual(measure.lines, 0)
        self.assertEqual(measure.functions, [])

    def test_production_cfg_items_and_cfg_like_text_remain_measured(self):
        text = (
            "// #[cfg(test)] mod fake_comment { fn hidden() {} }\n"
            '/* #[cfg(feature = "vistora-tests")] fn comment_seam() {} */\n'
            'const TEXT: &str = "#[cfg(test)] mod fake_string { fn hidden() {} }";\n'
            'const RAW: &str = r#"#[cfg(any(test, feature = "vistora-tests"))] fn raw_hidden() {}"#;\n'
            '#[cfg(feature = "frontend-api")]\n'
            "fn prod_frontend() -> u32 {\n"
            "    1\n"
            "}\n"
            "#[cfg(not(test))]\n"
            "fn prod_not_test() -> u32 {\n"
            "    2\n"
            "}\n"
            '#[cfg(any(test, feature = "other"))]\n'
            "fn prod_any_other() -> u32 {\n"
            "    3\n"
            "}\n"
            "#[cfg(unix)]\n"
            "fn prod_unix() -> u32 {\n"
            "    4\n"
            "}\n"
            '#[cfg_attr(feature = "x", cfg(test))]\n'
            "fn prod_cfg_attr() -> u32 {\n"
            "    5\n"
            "}\n"
        )
        measure = self.measure_inline(text)
        self.assertEqual(measure.lines, 22)
        self.assertEqual(
            [(item.name, item.lines) for item in measure.functions],
            [
                ("prod_frontend", 3),
                ("prod_not_test", 3),
                ("prod_any_other", 3),
                ("prod_unix", 3),
                ("prod_cfg_attr", 3),
            ],
        )

    def test_declaration_aware_blanking_covers_top_level_item_kinds(self):
        text = (
            "#[cfg(test)]\n"
            "pub(crate) use std::env;\n"
            "#[cfg(test)]\n"
            "const N: u32 = { let x = 1; x };\n"
            "#[cfg(test)]\n"
            "static mut S: u32 = 0;\n"
            "#[cfg(test)]\n"
            "type T = u32;\n"
            "#[cfg(test)]\n"
            "pub struct St { value: u32 }\n"
            "#[cfg(test)]\n"
            "enum E { A }\n"
            "#[cfg(test)]\n"
            "trait Tr {}\n"
            "#[cfg(test)]\n"
            "impl St { pub fn method(&self) -> u32 { 1 } }\n"
            "#[cfg(test)]\n"
            "extern crate foo;\n"
            "#[cfg(test)]\n"
            "macro_rules! mm { () => {}; }\n"
            "#[cfg(test)]\n"
            "const fn helper() -> u32 { 1 }\n"
            "pub(crate) fn keep() -> u32 {\n"
            "    1\n"
            "}\n"
        )
        measure = self.measure_inline(text)
        self.assertEqual(measure.lines, 3)
        self.assertEqual(
            [(item.name, item.lines, item.args) for item in measure.functions],
            [("keep", 3, 0)],
        )

    def test_check_reports_new_function_and_stale_allowlist(self):
        measures = [
            CHECKER.measure_file(FIXTURES, FIXTURES / "long_function.rs"),
            CHECKER.measure_file(FIXTURES, FIXTURES / "many_args.rs"),
        ]
        file_entry = CHECKER.FileEntry("long_function.rs", CHECKER.FILE_LINES_BUDGET + 500, 103)
        func_entry = CHECKER.FunctionEntry("many_args.rs", "many", None, 8, 109)
        violations, suggestions = CHECKER.check(
            measures,
            {"long_function.rs": file_entry},
            {("many_args.rs", "many"): func_entry},
        )
        self.assertEqual([(v.kind, v.metric, v.issue) for v in violations], [("function", "lines", "#103")])
        self.assertEqual(len(suggestions), 2)
        self.assertTrue(any("ratchet down" in item.message for item in suggestions))
        self.assertTrue(any("delete" in item.message for item in suggestions))

    def test_main_reports_over_budget_file_and_function_with_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/over.rs",
                long_const_lines() + long_function_text(),
            )
            summary = root / "github-summary.md"
            status, stdout, stderr = run_main(
                ["--root", str(root)],
                env={"GITHUB_STEP_SUMMARY": str(summary)},
            )
            self.assertEqual(status, 1)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: FAILED", stdout)
            self.assertIn("src/over.rs", stdout)
            self.assertIn("huge", stdout)
            self.assertIn("1104", stdout)
            self.assertIn("103", stdout)
            self.assertEqual(
                summary.read_text(encoding="utf-8"),
                "### Size budget\n"
                "- Result: **FAILED**\n"
                "- Allowlist: 0 file(s), 0 function(s)\n"
                "- Violations: 2\n"
                "- Stale/ratchet suggestions: 0\n"
                "\n"
                "| Kind | Path | Name | Metric | Measured | Budget | Issue |\n"
                "| --- | --- | --- | --- | ---: | ---: | --- |\n"
                "| file | `src/over.rs` | `-` | lines | 1104 | 1000 | - |\n"
                "| function | `src/over.rs` | `huge` | lines | 103 | 100 | - |\n",
            )

    def test_main_summary_appends_and_missing_env_is_ignored(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(root, "src/lib.rs", "pub(crate) fn ok() {}\n")
            summary = root / "github-summary.md"
            summary.write_text("existing\n", encoding="utf-8")
            status, stdout, stderr = run_main(
                ["--root", str(root)],
                env={"GITHUB_STEP_SUMMARY": str(summary)},
            )
            self.assertEqual(status, 0)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: OK", stdout)
            expected = (
                "existing\n"
                "### Size budget\n"
                "- Result: **OK**\n"
                "- Allowlist: 0 file(s), 0 function(s)\n"
                "- Violations: 0\n"
                "- Stale/ratchet suggestions: 0\n"
            )
            self.assertEqual(summary.read_text(encoding="utf-8"), expected)
            status, stdout, stderr = run_main(["--root", str(root)])
            self.assertEqual(status, 0)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: OK", stdout)
            self.assertEqual(summary.read_text(encoding="utf-8"), expected)

    def test_main_malformed_baseline_returns_2_and_reports_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            baseline = write_source(
                root, "size-budget.toml", '[[file]\npath = "src/x.rs"\n'
            )
            summary = root / "github-summary.md"
            env = {"GITHUB_STEP_SUMMARY": str(summary)}
            status, stdout, stderr = run_main(["--root", str(root)], env=env)
            self.assertEqual(status, 2)
            self.assertEqual(stdout, "")
            self.assertTrue(
                stderr.startswith(
                    f"size-budget: error: cannot read {baseline.resolve()}: "
                ),
                stderr,
            )
            self.assertFalse(summary.exists())

            baseline.write_text(
                '[[function]]\npath = "src/x.rs"\nname = "f"\nissue = 3\n',
                encoding="utf-8",
            )
            status, stdout, stderr = run_main(["--root", str(root)], env=env)
            self.assertEqual(status, 2)
            self.assertEqual(stdout, "")
            self.assertEqual(
                stderr,
                "size-budget: error: [[function]] src/x.rs::f has no max_lines/max_args\n",
            )
            self.assertFalse(summary.exists())

    def test_same_name_allowlist_exempts_one_highest_occurrence(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/lib.rs",
                function_text("paint", 8) + "\n" + function_text("paint", 4),
            )
            write_source(
                root,
                "size-budget.toml",
                '[[function]]\npath = "src/lib.rs"\nname = "paint"\n'
                "max_args = 8\nissue = 128\n",
            )
            status, stdout, stderr = run_main(["--root", str(root)])
            self.assertEqual(status, 0, stdout + stderr)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: OK", stdout)

    def test_same_name_allowlist_reports_additional_args_offender(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/lib.rs",
                function_text("paint", 8) + "\n" + function_text("paint", 6),
            )
            baseline = write_source(
                root,
                "size-budget.toml",
                '[[function]]\npath = "src/lib.rs"\nname = "paint"\n'
                "max_args = 8\nissue = 128\n",
            )
            measures = CHECKER.measure_tree(root)
            files, functions = CHECKER.load_baseline(baseline)
            violations, _suggestions = CHECKER.check(measures, files, functions)
            self.assertEqual(
                [
                    (v.path, v.name, v.metric, v.measured, v.budget)
                    for v in violations
                ],
                [("src/lib.rs", "paint", "args", 6, 5)],
            )
            status, stdout, stderr = run_main(["--root", str(root)])
            self.assertEqual(status, 1)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: FAILED", stdout)
            self.assertIn("paint", stdout)

    def test_same_name_allowlist_reports_additional_lines_offender(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(
                root,
                "src/lib.rs",
                function_text("draw", 0, 101) + "\n" + function_text("draw", 0, 100),
            )
            baseline = write_source(
                root,
                "size-budget.toml",
                '[[function]]\npath = "src/lib.rs"\nname = "draw"\n'
                "max_lines = 110\nissue = 129\n",
            )
            measures = CHECKER.measure_tree(root)
            files, functions = CHECKER.load_baseline(baseline)
            violations, _suggestions = CHECKER.check(measures, files, functions)
            self.assertEqual(
                [
                    (v.path, v.name, v.metric, v.measured, v.budget)
                    for v in violations
                ],
                [("src/lib.rs", "draw", "lines", 103, 100)],
            )

    def test_main_update_refuses_to_raise_existing_allowlist_maxima(self):
        cases = (
            (
                "file max_lines",
                "src/over.rs",
                long_const_lines(1010),
                '[[file]]\npath = "src/over.rs"\nmax_lines = 1001\nissue = 12\n',
                "src/over.rs: measured 1010 lines exceeds allowlisted "
                "max_lines 1001 (#12); --update will not raise an allowlist maximum\n",
            ),
            (
                "function max_lines",
                "src/func.rs",
                function_text("huge", 0, 100),
                '[[function]]\npath = "src/func.rs"\nname = "huge"\n'
                "max_lines = 102\nissue = 20\n",
                "src/func.rs::huge: measured 103 lines exceeds allowlisted "
                "max_lines 102 (#20); --update will not raise an allowlist maximum\n",
            ),
            (
                "function max_args",
                "src/func.rs",
                function_text("many", 7),
                '[[function]]\npath = "src/func.rs"\nname = "many"\n'
                "max_args = 6\nissue = 21\n",
                "src/func.rs::many: measured 7 args exceeds allowlisted "
                "max_args 6 (#21); --update will not raise an allowlist maximum\n",
            ),
        )
        for label, relative, source, baseline_text, expected_error in cases:
            with self.subTest(label):
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp)
                    write_source(root, relative, source)
                    baseline = write_source(
                        root, "size-budget.toml", baseline_text
                    )
                    before = baseline.read_text(encoding="utf-8")
                    status, stdout, stderr = run_main(
                        ["--root", str(root), "--update", "--issue", "99"]
                    )
                    self.assertEqual(status, 2)
                    self.assertEqual(stdout, "")
                    self.assertEqual(
                        stderr, f"size-budget: error: {expected_error}"
                    )
                    self.assertEqual(
                        baseline.read_text(encoding="utf-8"), before
                    )

    def test_main_update_ratchets_down_and_adds_new_entries(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(root, "src/big.rs", long_const_lines(1005))
            write_source(root, "src/func.rs", function_text("huge", 6, 100))
            write_source(root, "src/new.rs", long_const_lines(1002))
            baseline = write_source(
                root,
                "size-budget.toml",
                '[[file]]\npath = "src/big.rs"\nmax_lines = 1010\nissue = 12\n\n'
                '[[function]]\npath = "src/func.rs"\nname = "huge"\n'
                "max_lines = 110\nmax_args = 8\nissue = 13\n",
            )
            status, stdout, stderr = run_main(
                ["--root", str(root), "--update", "--issue", "42"]
            )
            self.assertEqual(status, 0, stdout + stderr)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: UPDATED", stdout)
            files, functions = CHECKER.load_baseline(baseline)
            self.assertEqual(set(files), {"src/big.rs", "src/new.rs"})
            self.assertEqual(
                (files["src/big.rs"].max_lines, files["src/big.rs"].issue),
                (1005, 12),
            )
            self.assertEqual(
                (files["src/new.rs"].max_lines, files["src/new.rs"].issue),
                (1002, 42),
            )
            self.assertEqual(
                (
                    functions[("src/func.rs", "huge")].max_lines,
                    functions[("src/func.rs", "huge")].max_args,
                    functions[("src/func.rs", "huge")].issue,
                ),
                (103, 6, 13),
            )

    def test_main_update_preserves_issues_and_requires_issue_for_new_offender(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            baseline_path = root / "size-budget.toml"
            write_source(
                root,
                "src/big.rs",
                long_const_lines() + long_function_text("huge"),
            )
            status, stdout, stderr = run_main(
                ["--root", str(root), "--update", "--issue", "10"]
            )
            self.assertEqual(status, 0)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: UPDATED", stdout)
            self.assertIn(
                "baseline: 1 file(s), 1 function(s); measured: 1 file(s), 1 function(s)",
                stdout,
            )
            files, functions = CHECKER.load_baseline(baseline_path)
            self.assertEqual(set(files), {"src/big.rs"})
            self.assertEqual(
                (files["src/big.rs"].max_lines, files["src/big.rs"].issue),
                (1104, 10),
            )
            self.assertEqual(
                (
                    functions[("src/big.rs", "huge")].max_lines,
                    functions[("src/big.rs", "huge")].max_args,
                    functions[("src/big.rs", "huge")].issue,
                ),
                (103, None, 10),
            )

            write_source(root, "src/new.rs", long_const_lines())
            status, stdout, stderr = run_main(
                ["--root", str(root), "--update", "--issue", "42"]
            )
            self.assertEqual(status, 0)
            self.assertEqual(stderr, "")
            self.assertIn("size-budget: UPDATED", stdout)
            self.assertIn(
                "baseline: 2 file(s), 1 function(s); measured: 2 file(s), 1 function(s)",
                stdout,
            )
            files, functions = CHECKER.load_baseline(baseline_path)
            self.assertEqual(set(files), {"src/big.rs", "src/new.rs"})
            self.assertEqual(
                (files["src/big.rs"].max_lines, files["src/big.rs"].issue),
                (1104, 10),
            )
            self.assertEqual(
                (files["src/new.rs"].max_lines, files["src/new.rs"].issue),
                (1001, 42),
            )
            self.assertEqual(
                (
                    functions[("src/big.rs", "huge")].max_lines,
                    functions[("src/big.rs", "huge")].issue,
                ),
                (103, 10),
            )

            write_source(root, "src/third.rs", long_const_lines())
            before = baseline_path.read_text(encoding="utf-8")
            status, stdout, stderr = run_main(["--root", str(root), "--update"])
            self.assertEqual(status, 2)
            self.assertEqual(stdout, "")
            self.assertEqual(
                stderr,
                "size-budget: error: new offender src/third.rs has no issue number; "
                "add it to size-budget.toml or pass --issue\n",
            )
            self.assertEqual(baseline_path.read_text(encoding="utf-8"), before)
            files, _functions = CHECKER.load_baseline(baseline_path)
            self.assertEqual(set(files), {"src/big.rs", "src/new.rs"})

    def test_main_stale_and_ratchet_suggestions(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_source(root, "src/small.rs", "pub(crate) fn small() {}\n")
            write_source(root, "src/ratchet.rs", long_const_lines(1010))
            write_source(
                root,
                "size-budget.toml",
                '[[file]]\npath = "src/gone.rs"\nmax_lines = 1001\nissue = 13\n\n'
                '[[file]]\npath = "src/ratchet.rs"\nmax_lines = 1030\nissue = 15\n\n'
                '[[file]]\npath = "src/small.rs"\nmax_lines = 1005\nissue = 12\n\n'
                '[[function]]\npath = "src/small.rs"\nname = "removed"\n'
                "max_lines = 120\nissue = 16\n\n"
                '[[function]]\npath = "src/small.rs"\nname = "small"\n'
                "max_lines = 105\nissue = 14\n",
            )
            status, stdout, stderr = run_main(["--root", str(root)])
            self.assertEqual(status, 0)
            self.assertEqual(stderr, "")
            self.assertEqual(
                stdout,
                "size-budget: OK\n"
                "  baseline: 3 file(s), 2 function(s); measured: 2 file(s), 1 function(s)\n"
                "  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5\n"
                "\n"
                "Stale / ratchet suggestions:\n"
                "  - src/gone.rs: allowlisted file no longer exists; delete its [[file]] entry\n"
                "  - src/ratchet.rs: max_lines 1030 -> 1010 (ratchet down with --update)\n"
                "  - src/small.rs: allowlisted file is now 1 lines (<= 1000); "
                "delete its stale [[file]] entry with --update\n"
                "  - src/small.rs::removed: allowlisted function no longer exists; "
                "delete its [[function]] entry\n"
                "  - src/small.rs::small: allowlisted max_lines is now 1 (<= 100); "
                "delete the stale entry/field with --update\n",
            )

    def test_guard_shares_size_budget_config_and_tokenizer(self):
        guard = load_guard()
        self.assertEqual(guard.TEST_FEATURES, CHECKER.TEST_FEATURES)
        self.assertEqual(guard.TEST_FEATURES, ("vistora-tests",))
        self.assertIs(guard.PATH_TOKEN_RE, guard.SIZE_BUDGET.TOKEN_RE)
        self.assertEqual(guard.PATH_TOKEN_RE.pattern, CHECKER.TOKEN_RE.pattern)
        text = "fn one() {\n    let value = 1;\n}\nfn two() {}\n"
        expected = [
            ("fn", 1),
            ("one", 1),
            ("(", 1),
            (")", 1),
            ("{", 1),
            ("let", 2),
            ("value", 2),
            ("=", 2),
            ("1", 2),
            (";", 2),
            ("}", 3),
            ("fn", 4),
            ("two", 4),
            ("(", 4),
            (")", 4),
            ("{", 4),
            ("}", 4),
        ]
        self.assertEqual(CHECKER.tokenize_with_lines(text), expected)
        self.assertEqual(
            guard.tokenize_source(text),
            [guard.Token(value, line) for value, line in expected],
        )


if __name__ == "__main__":
    unittest.main()
