#!/usr/bin/env python3
import importlib.util
import io
import math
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


AV = load_tool("av_sync_probe")
THREADS = load_tool("thread_sample")
FIXTURE = load_tool("make_playback_fixture")


class AvSyncProbeTests(unittest.TestCase):
    def test_parse_ppm_pixel_valid(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sample.ppm"
            path.write_bytes(b"P6\n# comment\n1 1\n255\n" + bytes([255, 128, 0]))
            rgb, luma = AV.parse_ppm_pixel(path)
            self.assertEqual(rgb, (255, 128, 0))
            self.assertAlmostEqual(
                luma, 0.2126 * 255 + 0.7152 * 128, places=3
            )

    def test_parse_ppm_pixel_rejects_bad_header_and_geometry(self):
        with tempfile.TemporaryDirectory() as tmp:
            bad_header = Path(tmp) / "bad_header.ppm"
            bad_header.write_bytes(b"P3\n1 1\n255\n255 255 255\n")
            with self.assertRaises(ValueError):
                AV.parse_ppm_pixel(bad_header)
            bad_geometry = Path(tmp) / "bad_geometry.ppm"
            bad_geometry.write_bytes(b"P6\n2 1\n255\n" + b"\x00" * 6)
            with self.assertRaises(ValueError):
                AV.parse_ppm_pixel(bad_geometry)
            truncated = Path(tmp) / "truncated.ppm"
            truncated.write_bytes(b"P6\n1 1\n255\n\x01\x02")
            with self.assertRaises(ValueError):
                AV.parse_ppm_pixel(truncated)

    def test_detect_video_onsets_interpolates_bright_transitions(self):
        samples = [
            (10.0, (10, 10, 10), 10.0),
            (10.1, (10, 10, 10), 20.0),
            (10.2, (200, 200, 200), 220.0),
            (10.3, (200, 200, 200), 220.0),
            (10.4, (10, 10, 10), 20.0),
            (10.5, (230, 230, 230), 230.0),
        ]
        onsets = AV.detect_video_onsets(samples)
        self.assertEqual(len(onsets), 2)
        self.assertAlmostEqual(
            onsets[0], 10.1 + (128.0 - 20.0) / (220.0 - 20.0) * 0.1, places=6
        )
        self.assertAlmostEqual(
            onsets[1], 10.4 + (128.0 - 20.0) / (230.0 - 20.0) * 0.1, places=6
        )

    def test_goertzel_ratio_detects_matching_frequency(self):
        rate = 48000
        samples = [
            math.sin(2 * math.pi * 1200 * i / rate) for i in range(480)
        ]
        self.assertGreater(AV.goertzel_ratio(samples, 1200), 0.9)
        self.assertLess(AV.goertzel_ratio(samples, 1800), 0.1)
        self.assertEqual(AV.goertzel_ratio([0.0] * 480, 1200), 0.0)

    def test_detect_audio_onsets_finds_beep(self):
        rate = 48000
        beep = [
            0.5 * math.sin(2 * math.pi * 1200 * i / rate)
            for i in range(int(0.2 * rate))
        ]
        mono = [0.0] * int(0.5 * rate) + beep + [0.0] * int(0.3 * rate)
        onsets = AV.detect_audio_onsets(mono, rate, 1200.0)
        self.assertEqual(len(onsets), 1)
        self.assertAlmostEqual(onsets[0], 0.5, delta=0.02)
        self.assertEqual(AV.detect_audio_onsets([0.0] * rate), [])

    def test_audio_timestamp_model_fits_linear_chunks(self):
        rate = 48000
        chunk_frames = 240
        chunk_bytes = chunk_frames * AV.FRAME_BYTES
        base = 100.0
        slope = 1.033 / rate
        chunks = []
        for index in range(5):
            byte_offset = index * chunk_bytes
            arrival = base + slope * index * chunk_frames
            chunks.append((byte_offset, b"\x00" * chunk_bytes, arrival))
        fitted_slope, intercept = AV.audio_timestamp_model(chunks)
        self.assertAlmostEqual(fitted_slope, slope, places=12)
        self.assertAlmostEqual(intercept, base, places=9)
        with self.assertRaises(RuntimeError):
            AV.audio_timestamp_model(chunks[:1])

    def test_pair_onsets_and_summarize(self):
        video = [1.010, 2.000, 3.050, 5.000]
        audio = [1.000, 2.010, 3.000, 5.900]
        pairs = AV.pair_onsets(video, audio)
        self.assertEqual(
            [pair["offset_ms"] for pair in pairs], [10.0, -10.0, 50.0]
        )
        self.assertEqual(
            pairs[0],
            {"video_onset_s": 1.01, "audio_onset_s": 1.0, "offset_ms": 10.0},
        )
        stats = AV.summarize(pairs)
        self.assertEqual(stats["count"], 3)
        self.assertEqual(stats["mean_ms"], 16.667)
        self.assertEqual(stats["median_ms"], 10.0)
        self.assertEqual(stats["min_ms"], -10.0)
        self.assertEqual(stats["max_ms"], 50.0)
        self.assertEqual(stats["spread_ms"], 60.0)
        self.assertEqual(stats["stdev_ms"], 30.551)

    def test_summarize_single_pair_and_empty(self):
        pairs = AV.pair_onsets([1.010], [1.000])
        stats = AV.summarize(pairs)
        self.assertEqual(stats["count"], 1)
        self.assertEqual(stats["mean_ms"], 10.0)
        self.assertEqual(stats["spread_ms"], 0.0)
        self.assertEqual(stats["stdev_ms"], 0.0)
        self.assertEqual(AV.summarize([]), {"count": 0})


class ThreadSampleTests(unittest.TestCase):
    def test_parse_stat_ticks_with_spaces_and_parentheses_in_comm(self):
        fields = [
            "S", "1", "1", "1", "0", "-1", "4194304", "10", "0", "0",
            "0", "25", "7", "0", "0",
        ]
        stat = "1234 (vistora native (render)) " + " ".join(fields) + "\n"
        self.assertEqual(THREADS.parse_stat_ticks(stat), 32)

    def test_parse_stat_ticks_rejects_malformed(self):
        with self.assertRaises(ValueError):
            THREADS.parse_stat_ticks("1234 vistora S 1")
        with self.assertRaises(ValueError):
            THREADS.parse_stat_ticks("1234 (vistora) S 1 2")

    def test_parse_vm_rss_kb(self):
        status = (
            "Name:\tvistora\n"
            "State:\tS (sleeping)\n"
            "VmRSS:\t  441120 kB\n"
            "Threads:\t68\n"
        )
        self.assertEqual(THREADS.parse_vm_rss_kb(status), 441120)
        self.assertIsNone(THREADS.parse_vm_rss_kb("Name:\tvistora\n"))

    def test_summarize_deltas_and_rounding(self):
        first = {
            "mono": 100.0,
            "total_ticks": 1100,
            "rss_kb": 441120,
            "threads": {
                100: {"comm": "vistora", "ticks": 500},
                101: {"comm": "vistora-native-render", "ticks": 200},
                102: {"comm": "worker", "ticks": 300},
                103: {"comm": "vistora-native-render", "ticks": 100},
            },
        }
        second = {
            "mono": 103.0,
            "total_ticks": 1140,
            "rss_kb": 441140,
            "threads": {
                100: {"comm": "vistora", "ticks": 519},
                101: {"comm": "vistora-native-render", "ticks": 211},
                102: {"comm": "worker", "ticks": 306},
                103: {"comm": "vistora-native-render", "ticks": 104},
            },
        }
        deltas = THREADS.compute_deltas(first, second, clk_tck=100)
        self.assertEqual([row["tid"] for row in deltas], [100, 101, 102, 103])
        result = THREADS.summarize(100, first, second, clk_tck=100)
        self.assertEqual(result["pid"], 100)
        self.assertEqual(result["duration_s"], 3.0)
        self.assertEqual(result["clk_tck"], 100)
        self.assertEqual(result["process_core_sum"], 0.133)
        self.assertEqual(result["rss_kb_start"], 441120)
        self.assertEqual(result["rss_kb_end"], 441140)
        self.assertEqual(result["threads_total"], 4)
        self.assertEqual(
            result["main_thread"],
            {
                "tid": 100,
                "comm": "vistora",
                "ticks_delta": 19,
                "ticks_per_s": 0.063,
            },
        )
        self.assertEqual(
            result["render_threads"],
            [
                {
                    "tid": 101,
                    "comm": "vistora-native-render",
                    "ticks_delta": 11,
                    "ticks_per_s": 0.037,
                },
                {
                    "tid": 103,
                    "comm": "vistora-native-render",
                    "ticks_delta": 4,
                    "ticks_per_s": 0.013,
                },
            ],
        )
        self.assertEqual(result["render_thread_ticks_per_s_sum"], 0.05)
        self.assertEqual(
            [row["tid"] for row in result["top_threads"]],
            [100, 101, 102, 103],
        )


class PlaybackFixtureTests(unittest.TestCase):
    def test_fixture_args_contents(self):
        args = FIXTURE.fixture_ffmpeg_args("fixture.mp4")
        joined = " ".join(args)
        self.assertEqual(args[0], "ffmpeg")
        self.assertIn("-f", args)
        self.assertIn("lavfi", args)
        self.assertIn("color=c=0x0a1c30", joined)
        self.assertIn("0x8b4513", joined)
        self.assertIn("color=white", joined)
        self.assertIn("lt(mod(n,30),6)", joined)
        self.assertIn("aevalsrc=", joined)
        self.assertIn("if(lt(mod(t,1),0.2)", joined)
        self.assertIn("sin(2*PI*1200*t)", joined)
        self.assertIn("s=48000", joined)
        self.assertIn("c=stereo", joined)
        self.assertIn("libx264", args)
        self.assertIn("yuv420p", joined)
        self.assertIn("+faststart", args)
        self.assertIn("aac", args)
        self.assertEqual(args[-1], "fixture.mp4")
        self.assertEqual(args[args.index("-t") + 1], "120")

    def test_orientation_args_contents(self):
        args = FIXTURE.orientation_ffmpeg_args("orientation.mp4")
        joined = " ".join(args)
        self.assertEqual(args[0], "ffmpeg")
        self.assertIn("color=c=red:s=1920x1080:r=30:d=10", joined)
        self.assertIn(
            "drawbox=x=0:y=ih/2:w=iw:h=ih/2:color=green:t=fill", joined
        )
        self.assertIn("anullsrc=r=48000:cl=stereo", joined)
        self.assertIn("libx264", args)
        self.assertIn("yuv420p", joined)
        self.assertIn("aac", args)
        self.assertEqual(args[-1], "orientation.mp4")
        self.assertEqual(args[args.index("-t") + 1], "10")

    def test_dry_run_prints_commands_without_creating_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp) / "fixture"
            stdout = io.StringIO()
            with redirect_stdout(stdout):
                FIXTURE.main(["--out-dir", str(out_dir), "--dry-run"])
            output = stdout.getvalue()
            self.assertIn("ffmpeg", output)
            self.assertIn("Viewport Test (2026).mp4", output)
            self.assertIn("Orientation Test (2026).mp4", output)
            self.assertFalse(out_dir.exists())
            stdout = io.StringIO()
            with redirect_stdout(stdout):
                FIXTURE.main([
                    "--out-dir",
                    str(out_dir),
                    "--dry-run",
                    "--skip-orientation",
                ])
            self.assertIn("Viewport Test (2026).mp4", stdout.getvalue())
            self.assertNotIn("Orientation Test", stdout.getvalue())
            self.assertFalse(out_dir.exists())

    def test_invalid_seconds_rejected(self):
        with self.assertRaises(ValueError):
            FIXTURE.fixture_ffmpeg_args("x.mp4", seconds=0)
        with self.assertRaises(ValueError):
            FIXTURE.fixture_ffmpeg_args("x.mp4", seconds=-1)
        with self.assertRaises(ValueError):
            FIXTURE.orientation_ffmpeg_args("x.mp4", seconds=0)
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp) / "fixture"
            with self.assertRaises(SystemExit) as context:
                FIXTURE.main([
                    "--out-dir",
                    str(out_dir),
                    "--seconds",
                    "0",
                    "--dry-run",
                ])
            self.assertIn("seconds must be positive", str(context.exception))
            self.assertFalse(out_dir.exists())


if __name__ == "__main__":
    unittest.main()
