#!/usr/bin/env python3
"""Small stdlib-only self-tests for scripts/size-budget.py fixtures."""

from __future__ import annotations

import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent
FIXTURES = ROOT / "fixtures"
sys.dont_write_bytecode = True


def load_checker():
    spec = importlib.util.spec_from_file_location("size_budget", ROOT / "size-budget.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


CHECKER = load_checker()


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


if __name__ == "__main__":
    unittest.main()
