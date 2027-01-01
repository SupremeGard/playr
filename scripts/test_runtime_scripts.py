#!/usr/bin/env python3
import importlib.util
import io
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.dont_write_bytecode = True


def load_tool(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


BENCH = load_tool("runtime_benchmark")
VERIFY = load_tool("verify_runtime")


class RuntimeBenchmarkTests(unittest.TestCase):
    def test_parse_proc_stat_line(self):
        line = "1234 (vistora native (render)) S 4242 1 1 0 -1 4194304 10 0 0 0 25 7 0 0\n"
        self.assertEqual(BENCH.parse_proc_stat_line(line), (4242, 32))
        with_reaped = "1234 (x) S 4242 1 1 0 -1 4194304 10 0 0 0 25 7 3 4\n"
        self.assertEqual(BENCH.parse_proc_stat_line(with_reaped), (4242, 39))
        with self.assertRaises(ValueError):
            BENCH.parse_proc_stat_line("1234 broken")
        with self.assertRaises(ValueError):
            BENCH.parse_proc_stat_line("1234 (x) S 1 2")

    def test_parse_proc_status_rss(self):
        self.assertEqual(
            BENCH.parse_proc_status_rss_kb("Name:\tvistora\nVmRSS:\t 441120 kB\n"),
            441120,
        )
        self.assertIsNone(BENCH.parse_proc_status_rss_kb("Name:\tvistora\n"))

    def test_parse_ps_time(self):
        self.assertAlmostEqual(BENCH.parse_ps_time("0:00.50"), 0.5)
        self.assertAlmostEqual(BENCH.parse_ps_time("1:02.25"), 62.25)
        self.assertAlmostEqual(BENCH.parse_ps_time("2-01:02:03"), 2 * 86400 + 3723)
        with self.assertRaises(ValueError):
            BENCH.parse_ps_time("1")

    def test_build_tree_sum(self):
        rows = [
            {"pid": 10, "ppid": 1, "cpu_seconds": 1.0, "rss_kb": 100.0},
            {"pid": 11, "ppid": 10, "cpu_seconds": 0.5, "rss_kb": 50.0},
            {"pid": 12, "ppid": 99, "cpu_seconds": 4.0, "rss_kb": 400.0},
        ]
        tree = BENCH.build_tree_sum(rows, 10, 5.0)
        self.assertEqual(tree["cpu_seconds"], 1.5)
        self.assertEqual(tree["rss_kb"], 150.0)
        self.assertEqual(tree["process_count"], 2)
        self.assertEqual(tree["timestamp"], 5.0)
        with self.assertRaises(BENCH.MetricError):
            BENCH.build_tree_sum(rows, 404, 5.0)

    def test_build_tree_missing_cpu(self):
        rows = [{"pid": 10, "ppid": 1, "cpu_seconds": None, "rss_kb": 100.0}]
        tree = BENCH.build_tree_sum(rows, 10, 1.0)
        self.assertIsNone(tree["cpu_seconds"])
        self.assertEqual(tree["rss_kb"], 100.0)

    def test_metric_summary(self):
        samples = [
            {"timestamp": 1.0, "cpu_seconds": 1.0, "rss_kb": 100.0, "process_count": 1},
            {"timestamp": 2.0, "cpu_seconds": 1.5, "rss_kb": 120.0, "process_count": 2},
        ]
        metrics = BENCH._metric_summary_from_samples(samples, None)
        self.assertEqual(metrics["avg_cpu_cores"], 0.5)
        self.assertEqual(metrics["peak_rss_kb"], 120.0)
        self.assertEqual(metrics["sample_span_s"], 1.0)
        short = BENCH._metric_summary_from_samples(samples[:1], None)
        self.assertIsNone(short["avg_cpu_cores"])
        self.assertIn("fewer than two", short["metric_error"])

    def test_parse_tasklist_and_windows_rows(self):
        self.assertEqual(
            BENCH.parse_tasklist_csv('"vistora.exe","123","Console","1","12,345 K"\n'),
            12345.0,
        )
        rows = BENCH.parse_windows_rows(
            '[{"pid": 1, "ppid": 0, "cpu": 0.25, "rss_kb": 64.0}]'
        )
        self.assertEqual(rows[0]["cpu_seconds"], 0.25)
        wrapped = BENCH.parse_windows_rows(
            '{"pid": 2, "ppid": 1, "cpu": 0.5, "rss_kb": 128.0}'
        )
        self.assertEqual(wrapped[0]["pid"], 2)

    def test_summarize_metric(self):
        summary = BENCH.summarize_metric([1.0, 2.0, 3.0], 3)
        self.assertEqual(
            summary,
            {"count": 3, "median": 2.0, "min": 1.0, "max": 3.0, "range": 2.0},
        )
        self.assertIsNone(BENCH.summarize_metric([]))

    def test_markdown_report_blocked_without_numbers(self):
        report = {
            "generated_at": "2026-01-01T00:00:00Z",
            "script": "scripts/runtime_benchmark.py",
            "config": {"runs": 1, "sample_interval_s": 0.1},
            "environment": {
                "platform": {
                    "system": "Test",
                    "release": "1",
                    "machine": "x86_64",
                    "python": "3.11",
                    "cpu_count": 2,
                    "load_average": None,
                },
                "binaries": {"playr": None, "vistora": None, "ffmpeg": None, "mpv": None, "vlc": None, "yt_dlp": None},
                "versions": {},
            },
            "scenarios": [
                {"name": "cli-startup", "status": "BLOCKED", "method": "m", "reason": "missing"}
            ],
        }
        text = BENCH.markdown_report(report)
        self.assertIn("**BLOCKED**", text)
        self.assertIn("missing", text)

    def test_self_test(self):
        with redirect_stdout(io.StringIO()) as stdout:
            self.assertEqual(BENCH.self_test(), 0)
        self.assertIn("PASS", stdout.getvalue())


class VerifyRuntimeTests(unittest.TestCase):
    def test_isolated_env_removes_playr_and_isolates_state(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = VERIFY.isolated_env(root, extra={"PLAYR_PROFILE": "alpha"})
            self.assertEqual(env["HOME"], str(root / "home"))
            self.assertEqual(env["XDG_STATE_HOME"], str(root / "state"))
            self.assertEqual(env["PLAYR_NO_AUTO_DOWNLOAD"], "1")
            self.assertEqual(env["PLAYR_PROFILE"], "alpha")
            self.assertNotIn("TMDB_API_KEY", env)
            self.assertTrue((root / "runtime").is_dir())

    def test_scrub_and_command_text(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertEqual(
                VERIFY.scrub(f"{root}/state/x {VERIFY.REPO_ROOT}/y", root),
                "<TMP>/state/x <REPO>/y",
            )
            self.assertEqual(
                VERIFY.command_text(["tool", "arg with space", "plain"], root),
                "tool 'arg with space' plain",
            )
            self.assertEqual(VERIFY.clipped("abcdef", 3), "abc...")
            self.assertEqual(VERIFY.clipped("abc", 10), "abc")

    def test_probe_helpers(self):
        ok = VERIFY.probe("x", "PASS", "method", detail="d")
        self.assertEqual(ok["status"], "PASS")
        self.assertEqual(ok["detail"], "d")
        blocked = VERIFY.blocked("x", "method", "missing tool")
        self.assertEqual(blocked["status"], "BLOCKED")
        self.assertEqual(blocked["reason"], "missing tool")

    def test_self_test(self):
        with redirect_stdout(io.StringIO()) as stdout:
            self.assertEqual(VERIFY.self_test(), 0)
        self.assertIn("PASS", stdout.getvalue())

    def test_help_flags(self):
        with redirect_stdout(io.StringIO()) as stdout:
            with self.assertRaises(SystemExit) as context:
                BENCH.build_parser().parse_args(["--help"])
        self.assertEqual(context.exception.code, 0)
        self.assertIn("Cross-platform runtime benchmark harness", stdout.getvalue())


if __name__ == "__main__":
    unittest.main()
