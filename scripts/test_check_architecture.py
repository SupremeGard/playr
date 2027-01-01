#!/usr/bin/env python3

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True

SCRIPT = Path(__file__).resolve().parent / "check_architecture.py"
UI = "crates/vistora/src"


class ArchitectureGuardFixtureTests(unittest.TestCase):
    def write_fixture(self, files: dict[str, str]) -> Path:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "crates" / "playr" / "src").mkdir(parents=True)
        for rel, text in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return root

    def run_guard(self, root: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--root", str(root)],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_clean_fixture_passes_with_comments_strings_and_tests_ignored(self):
        root = self.write_fixture(
            {
                "crates/playr/src/lib.rs": (
                    "pub(crate) fn clean(text: &str) -> String {\n"
                    "    // crate::vistora::services::MediaRef in a comment\n"
                    '    let _note = "crate::vistora and vistora are only text";\n'
                    "    crate::util::normalize(text)\n"
                    "}\n"
                    "\n"
                    "#[cfg(test)]\n"
                    "mod tests {\n"
                    "    fn uses_vistora() {\n"
                    "        let _ = crate::vistora::services::MediaRef::default();\n"
                    "        let _ = vistora::test_api::Page::Home;\n"
                    "    }\n"
                    "}\n"
                ),
                f"{UI}/pages/home.rs": (
                    "use crate::services::MediaRef;\n"
                    "use playr::backend::normalize;\n"
                    "\n"
                    "pub(crate) fn clean(media: &MediaRef) -> String {\n"
                    "    let _ = media;\n"
                    '    normalize("Title")\n'
                    "}\n"
                    "\n"
                    "#[cfg(test)]\n"
                    "mod tests {\n"
                    "    #[test]\n"
                    "    fn later() {\n"
                    '        let _ = std::env::var("X");\n'
                    '        let _ = playr::backend::release::parse("S01E02");\n'
                    "    }\n"
                    "}\n"
                ),
                f"{UI}/components/card.rs": (
                    "use crate::services::MediaRef;\n"
                    "\n"
                    "pub(crate) fn label(_media: &MediaRef) -> &'static str {\n"
                    "    // rgb(0x112233)\n"
                    '    let _css = "rgb(0x445566)";\n'
                    '    "Ok"\n'
                    "}\n"
                ),
                f"{UI}/state/state.rs": (
                    "use crate::services::MediaRef;\n"
                    "use playr::backend::normalize;\n"
                    "\n"
                    "pub(crate) fn clean(_media: &MediaRef) -> String {\n"
                    '    normalize("Title")\n'
                    "}\n"
                ),
                f"{UI}/app_helpers/helper.rs": (
                    "use crate::services::MediaRef;\n"
                    "\n"
                    "pub(crate) fn clean(_media: &MediaRef) {}\n"
                ),
                f"{UI}/services/svc.rs": (
                    "pub(crate) fn parse(raw: &str) {\n"
                    "    let _ = playr::backend::release::parse(raw);\n"
                    "}\n"
                ),
                f"{UI}/theme.rs": (
                    "pub(crate) fn theme() -> u32 {\n"
                    "    rgb(0x080706)\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("7 file(s)", result.stdout)

    def test_core_referencing_vistora_fails(self):
        root = self.write_fixture(
            {
                "crates/playr/src/core.rs": (
                    "pub(crate) fn thing() {}\n"
                    "use crate::vistora::services::MediaRef;\n"
                    "use vistora::test_api::Page;\n"
                ),
                "crates/playr/src/bin/tool.rs": (
                    "fn main() {\n"
                    "    let _ = crate::vistora::run();\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("crates/playr/src/core.rs:2: core-vistora:", result.stdout)
        self.assertIn("crates/playr/src/core.rs:3: core-vistora:", result.stdout)
        self.assertIn("crates/playr/src/bin/tool.rs:2: core-vistora:", result.stdout)
        self.assertIn("3 violation(s)", result.stdout)

    def test_core_whitespace_split_vistora_paths_fail(self):
        root = self.write_fixture(
            {
                "crates/playr/src/core.rs": (
                    "pub(crate) fn thing() {}\n"
                    "use crate\n"
                    "    :: vistora::services::MediaRef;\n"
                    "use crate::{vistora::test_api::Page};\n"
                    "fn other() { let _ = vistora::run(); }\n"
                    "fn split_call() { let _ = crate\n"
                    "    :: vistora::run(); }\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("crates/playr/src/core.rs:3: core-vistora:", result.stdout)
        self.assertIn("crates/playr/src/core.rs:4: core-vistora:", result.stdout)
        self.assertIn("crates/playr/src/core.rs:5: core-vistora:", result.stdout)
        self.assertIn("crates/playr/src/core.rs:7: core-vistora:", result.stdout)
        self.assertIn("4 violation(s)", result.stdout)

    def test_pages_and_components_cross_crate_paths_are_restricted(self):
        root = self.write_fixture(
            {
                f"{UI}/pages/home.rs": (
                    "use crate::services::MediaRef;\n"
                    "use playr::backend::release::parse;\n"
                    "use playr::backend::normalize;\n"
                    "use playr::backend::search::Hit;\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("home.rs:1:", result.stdout)
        self.assertIn(
            f"{UI}/pages/home.rs:2: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn("playr::backend::release", result.stdout)
        self.assertNotIn("home.rs:3:", result.stdout)
        self.assertIn(
            f"{UI}/pages/home.rs:4: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn("playr::backend::search", result.stdout)
        self.assertIn("2 violation(s)", result.stdout)

    def test_non_pages_ui_cross_crate_paths_are_restricted(self):
        root = self.write_fixture(
            {
                f"{UI}/state/state.rs": (
                    "use crate::services::MediaRef;\n"
                    "use playr::backend::release::parse;\n"
                    "use playr::backend::normalize;\n"
                    "\n"
                    "pub(crate) fn clean(_media: &MediaRef) -> String {\n"
                    '    let _ = parse("S01E02");\n'
                    '    normalize("Title")\n'
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("state.rs:1:", result.stdout)
        self.assertIn(
            f"{UI}/state/state.rs:2: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn("playr::backend::release", result.stdout)
        self.assertNotIn("state.rs:3:", result.stdout)
        self.assertIn("1 violation(s)", result.stdout)

    def test_ui_grouped_and_split_core_imports_allow_only_exact_normalize(self):
        root = self.write_fixture(
            {
                f"{UI}/pages/home.rs": (
                    "use playr::backend::{normalize};\n"
                    "use playr::{backend::normalize};\n"
                    "use playr::{backend::{normalize}};\n"
                    "use playr::backend::normalize;\n"
                    "pub(crate) fn clean() -> String {\n"
                    "    playr\n"
                    "        ::backend\n"
                    '        ::normalize("Title")\n'
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("0 violation(s)", result.stdout)

    def test_ui_grouped_split_and_alias_paths_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/pages/home.rs": (
                    "use playr::backend::{normalize, release::parse};\n"
                    "use playr::{backend::search::Hit};\n"
                    "use playr\n"
                    "    :: backend\n"
                    "    :: release::parse;\n"
                    "use crate as c;\n"
                    "use playr as p;\n"
                    "use crate::{self as c2};\n"
                    "use playr::{self as p2};\n"
                    "use playr::backend::{self as backend_alias};\n"
                    "use playr::{backend::normalize};\n"
                    "use playr::backend::normalize;\n"
                    "use super as up;\n"
                    "use super::{self as up2};\n"
                    "pub(crate) fn split_ok() -> String {\n"
                    "    playr\n"
                    "        :: backend\n"
                    '        :: normalize("Title")\n'
                    "}\n"
                    "use playr::{backend::normalize as norm};\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/pages/home.rs:1: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn(
            "playr::backend::release::parse is not allowed outside services",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:2: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:3: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:6: ui-crate-alias: use crate as c "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:7: ui-crate-alias: use playr as p "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:8: ui-crate-alias: use crate as c2 "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:9: ui-crate-alias: use playr as p2 "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:10: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:13: ui-crate-alias: use super as up "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:14: ui-crate-alias: use super as up2 "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/pages/home.rs:20: ui-crate-alias: "
            "use playr::backend::normalize as norm is not allowed outside services",
            result.stdout,
        )
        for absent in (
            "home.rs:4:",
            "home.rs:5:",
            "home.rs:11:",
            "home.rs:12:",
            "home.rs:15:",
            "home.rs:17:",
        ):
            self.assertNotIn(absent, result.stdout)
        self.assertIn("11 violation(s)", result.stdout)

    def test_non_service_ui_direct_io_is_restricted(self):
        root = self.write_fixture(
            {
                f"{UI}/app_helpers/helper.rs": (
                    "pub(crate) fn read(path: &str) {\n"
                    "    let _ = std::fs::read(path);\n"
                    "}\n"
                ),
                f"{UI}/app_remux/stream.rs": (
                    "pub(crate) fn net() {\n"
                    "    let _ = std::net::TcpStream::connect(\"127.0.0.1:80\");\n"
                    "    let _ = ureq::get(\"https://example.com\");\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:2: app-io-boundary:",
            result.stdout,
        )
        self.assertIn("std::fs", result.stdout)
        self.assertIn(
            f"{UI}/app_remux/stream.rs:2: app-io-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_remux/stream.rs:3: app-io-boundary:",
            result.stdout,
        )
        self.assertIn("3 violation(s)", result.stdout)

    def test_test_only_files_are_ignored(self):
        root = self.write_fixture(
            {
                f"{UI}/state/mod.rs": (
                    "mod home_state;\n"
                    "#[cfg(test)]\n"
                    "mod tests;\n"
                    "#[cfg(test)]\n"
                    "mod tests_helpers;\n"
                    "#[cfg(test)]\n"
                    "mod helper_test;\n"
                    "#[cfg(test)]\n"
                    "mod test_support;\n"
                    "#[cfg(test)]\n"
                    "mod tests_pages;\n"
                    "#[cfg(test)]\n"
                    "mod size_filter_tests;\n"
                ),
                f"{UI}/state/tests.rs": (
                    "use playr::backend::history::HistoryEntry;\n"
                    "mod fixture;\n"
                ),
                f"{UI}/state/tests_helpers.rs": "use playr::backend::release::parse;\n",
                f"{UI}/state/helper_test.rs": "use playr::backend::release::parse;\n",
                f"{UI}/state/test_support.rs": "use playr::backend::release::parse;\n",
                f"{UI}/state/tests/fixture.rs": "use playr::backend::release::parse;\n",
                f"{UI}/app_helpers.rs": "#[cfg(test)]\nmod tests;\n",
                f"{UI}/app_helpers/tests.rs": (
                    "pub(crate) fn read() {\n"
                    '    let _ = std::fs::read("path");\n'
                    "}\n"
                ),
                f"{UI}/pages/home.rs": (
                    "#[cfg(test)]\n"
                    "mod tests;\n"
                    "#[cfg(test)]\n"
                    "mod subtitle_torrent_fixture;\n"
                ),
                f"{UI}/pages/home/tests.rs": "mod io;\n",
                f"{UI}/pages/home/tests/io.rs": (
                    "pub(crate) fn env() {\n"
                    '    let _ = std::env::var("X");\n'
                    "}\n"
                ),
                f"{UI}/services/system/mod.rs": (
                    "mod command_palette;\n"
                    "#[cfg(test)]\n"
                    "mod loopback_fixture;\n"
                ),
                f"{UI}/services/system/command_palette.rs": "#[cfg(test)]\nmod tests;\n",
                f"{UI}/services/system/command_palette/tests.rs": (
                    "use crate::navigation::Page;\n"
                    "use super::super::pages::search::SearchState;\n"
                ),
                f"{UI}/state/tests_pages.rs": "use crate::pages::home;\n",
                f"{UI}/components/mod.rs": "#[cfg(test)]\nmod tests;\n",
                f"{UI}/components/tests.rs": "mod actions;\n",
                f"{UI}/components/tests/actions.rs": "use super::super::pages::home;\n",
                f"{UI}/state/size_filter_tests.rs": (
                    "use crate::pages::home;\n"
                    "use playr::backend::release::parse;\n"
                ),
                f"{UI}/pages/home/subtitle_torrent_fixture.rs": (
                    "use playr::backend::release::parse;\n"
                    "\n"
                    "pub(crate) fn env() {\n"
                    '    let _ = std::env::var("X");\n'
                    "}\n"
                ),
                f"{UI}/services/system/loopback_fixture.rs": (
                    "use crate::pages::search::SearchState;\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("0 violation(s)", result.stdout)

    def test_declaration_aware_exemptions_cover_feature_path_and_nested_modules(self):
        root = self.write_fixture(
            {
                f"{UI}/state/mod.rs": (
                    "mod prod;\n"
                    '#[cfg(feature = "vistora-tests")]\n'
                    "mod feature_tests;\n"
                    '#[cfg(all(test, feature = "vistora-tests"))]\n'
                    "mod all_tests;\n"
                    "#[cfg(test)]\n"
                    "mod declared_tests;\n"
                ),
                f"{UI}/state/prod.rs": "use crate::services::MediaRef;\n",
                f"{UI}/state/feature_tests.rs": (
                    "use crate::pages::home::HomeView;\n"
                    "use std::{env, fs};\n"
                    "pub(crate) fn hook(path: &std::path::Path) {\n"
                    '    let _ = env::var("X");\n'
                    '    let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n'
                    "    let _ = path.exists();\n"
                    "    let _ = fs::read(\"x\");\n"
                    "}\n"
                ),
                f"{UI}/state/all_tests.rs": "use crate::components::hero::HeroSlide;\n",
                f"{UI}/state/declared_tests.rs": (
                    "use crate::pages::home::HomeView;\n"
                    "mod nested;\n"
                ),
                f"{UI}/state/declared_tests/nested.rs": "use crate::pages::home;\n",
                f"{UI}/app_remux.rs": (
                    '#[cfg(feature = "vistora-tests")]\n'
                    '#[path = "app_serve_test.rs"]\n'
                    "pub(crate) mod test_serve;\n"
                ),
                f"{UI}/app_serve_test.rs": "use playr::backend::release::parse;\n",
                f"{UI}/state/search_state.rs": (
                    '#[cfg(feature = "vistora-tests")]\n'
                    "mod enrichment_test_hook;\n"
                ),
                f"{UI}/state/search_state/enrichment_test_hook.rs": (
                    "use std::path::PathBuf;\n"
                    "pub(super) fn hold(cancelled: &dyn Fn() -> bool) -> bool {\n"
                    '    let path = PathBuf::from(std::env::var_os("X").unwrap_or_default());\n'
                    "    let _ = std::fs::read(\"x\");\n"
                    "    std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    while path.exists() {\n"
                    "        if cancelled() {\n"
                    "            return false;\n"
                    "        }\n"
                    "    }\n"
                    "    true\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("0 violation(s)", result.stdout)

    def test_production_name_lookalikes_without_cfg_declaration_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/components/mod.rs": (
                    "mod foo_test;\n"
                    "mod helper_test;\n"
                    "mod tests;\n"
                ),
                f"{UI}/components/foo_test.rs": "use crate::pages::home;\n",
                f"{UI}/components/helper_test.rs": "use playr::backend::release::parse;\n",
                f"{UI}/components/tests.rs": "mod actions;\n",
                f"{UI}/components/tests/actions.rs": "use crate::pages::home;\n",
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/components/foo_test.rs:1: components-to-pages:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/helper_test.rs:1: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/tests/actions.rs:1: components-to-pages:",
            result.stdout,
        )
        self.assertIn("3 violation(s)", result.stdout)

    def test_fixture_suffix_does_not_exempt_similar_production_files(self):
        root = self.write_fixture(
            {
                f"{UI}/pages/home.rs": (
                    "mod fixture_loader;\n"
                    "#[cfg(test)]\n"
                    "mod subtitle_torrent_fixture;\n"
                ),
                f"{UI}/pages/home/fixture_loader.rs": (
                    "use playr::backend::release::parse;\n"
                ),
                f"{UI}/pages/home/subtitle_torrent_fixture.rs": (
                    "use playr::backend::release::parse;\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/pages/home/fixture_loader.rs:1: ui-crate-boundary:",
            result.stdout,
        )
        self.assertNotIn("subtitle_torrent_fixture.rs", result.stdout)
        self.assertIn("1 violation(s)", result.stdout)

    def test_services_referencing_ui_modules_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/services/system/command_palette/commands.rs": (
                    "use crate::services::MediaRef;\n"
                    "use crate::navigation::Page;\n"
                    "use crate::pages::search::SearchState;\n"
                    "use crate::components::poster_card::OpenHandler;\n"
                    "use crate::state::search_state::SearchState;\n"
                    "use crate::theme::apply;\n"
                    "use crate::player_shell::PlayerShellState;\n"
                    "use crate::player_snapshot::Snapshot;\n"
                    "use crate::persistence::FlushMode;\n"
                    "use crate::accessors::View;\n"
                    "use crate::app::VistoraView;\n"
                    "use crate::app_boot::controllers::new_view;\n"
                    "use crate::app_events::palette::run;\n"
                    "use crate::services::app_services::allowed;\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("commands.rs:1:", result.stdout)
        self.assertNotIn("commands.rs:14:", result.stdout)
        for line in range(2, 14):
            self.assertIn(
                f"{UI}/services/system/command_palette/commands.rs:{line}: services-to-ui:",
                result.stdout,
            )
        self.assertIn("12 violation(s)", result.stdout)

    def test_services_relative_super_paths_to_ui_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/services/system/command_palette/commands.rs": (
                    "use super::super::pages::search::SearchState;\n"
                    "use super::navigation::Page;\n"
                    "use super::super::services::MediaRef;\n"
                    "use super::super::state_dir_at::StateDir;\n"
                    "use super::super::super::components::poster_card::OpenHandler;\n"
                    "use super::super::app_events::palette::run;\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/services/system/command_palette/commands.rs:1: services-to-ui:",
            result.stdout,
        )
        self.assertIn(
            "super::super::pages is not allowed in services",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/system/command_palette/commands.rs:2: services-to-ui:",
            result.stdout,
        )
        self.assertNotIn("commands.rs:3:", result.stdout)
        self.assertNotIn("commands.rs:4:", result.stdout)
        self.assertIn(
            f"{UI}/services/system/command_palette/commands.rs:5: services-to-ui:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/system/command_palette/commands.rs:6: services-to-ui:",
            result.stdout,
        )
        self.assertIn("4 violation(s)", result.stdout)

    def test_services_grouped_split_and_alias_imports_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/services/system/grouped.rs": (
                    "use crate::{pages::search::SearchState, components::poster::Card};\n"
                    "use super::super::{components::poster_card::OpenHandler};\n"
                    "use crate\n"
                    "    :: navigation::Page;\n"
                    "use crate::{state::search_state::SearchState};\n"
                    "pub(crate) fn bare() { let _ = theme::apply(); }\n"
                    "use crate as c;\n"
                    "use playr as p;\n"
                    "use crate::{self as c2};\n"
                    "use crate::{services::app_services::allowed};\n"
                    "use super::{super::{services::MediaRef}};\n"
                    "use crate::{\n"
                    "    pages::home,\n"
                    "};\n"
                    "pub(crate) fn core_ok() { let _ = playr\n"
                    "    :: backend :: release::parse(\"x\"); }\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/services/system/grouped.rs:1: services-to-ui:",
            result.stdout,
        )
        self.assertIn("crate::pages is not allowed in services", result.stdout)
        self.assertIn("crate::components is not allowed in services", result.stdout)
        self.assertIn(
            f"{UI}/services/system/grouped.rs:2: services-to-ui:",
            result.stdout,
        )
        self.assertIn(
            "super::super::components is not allowed in services",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/system/grouped.rs:4: services-to-ui:",
            result.stdout,
        )
        self.assertIn("crate::navigation is not allowed in services", result.stdout)
        self.assertIn(
            f"{UI}/services/system/grouped.rs:5: services-to-ui:",
            result.stdout,
        )
        self.assertIn("crate::state is not allowed in services", result.stdout)
        self.assertIn(
            f"{UI}/services/system/grouped.rs:6: services-to-ui:",
            result.stdout,
        )
        self.assertIn("theme is not allowed in services", result.stdout)
        self.assertIn(
            f"{UI}/services/system/grouped.rs:7: ui-crate-alias: use crate as c "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/system/grouped.rs:8: ui-crate-alias: use playr as p "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/system/grouped.rs:9: ui-crate-alias: use crate as c2 "
            "is not allowed in UI production code",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/system/grouped.rs:13: services-to-ui:",
            result.stdout,
        )
        for absent in ("grouped.rs:10:", "grouped.rs:11:", "grouped.rs:12:", "grouped.rs:15:"):
            self.assertNotIn(absent, result.stdout)
        self.assertIn("10 violation(s)", result.stdout)

    def test_services_grouped_and_split_core_paths_pass(self):
        root = self.write_fixture(
            {
                f"{UI}/services/catalog/catalog_clean.rs": (
                    "use playr::backend::{cli::Cli, release::parse};\n"
                    "use playr::{backend::util::FileMode, backend::media::{Height, is_url}};\n"
                    "use playr\n"
                    "    :: backend\n"
                    "    :: normalize;\n"
                    "use crate::{services::MediaRef};\n"
                    "pub(crate) fn helper() {\n"
                    '    let _ = playr :: backend :: normalize("Title");\n'
                    '    let _ = playr\n'
                    "        :: backend\n"
                    '        :: release::parse("S01E02");\n'
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("0 violation(s)", result.stdout)

    def test_services_ui_framework_paths_fail_and_test_modules_exempt(self):
        root = self.write_fixture(
            {
                f"{UI}/services/mod.rs": (
                    "mod catalog;\n"
                    "#[cfg(test)]\n"
                    "mod ui_framework_test;\n"
                ),
                f"{UI}/services/ui_framework_test.rs": "use gpui_kit::Context;\n",
                f"{UI}/services/catalog/clean.rs": (
                    "use playr::backend::{release::parse};\n"
                    "use std::{collections::HashMap};\n"
                ),
                f"{UI}/services/catalog/ui_dep.rs": (
                    "use gpui_kit::{Context, Window};\n"
                    "use gpui_webview::WebView;\n"
                    "use wry;\n"
                    "use gpui_kit as gk;\n"
                    "extern crate wry as raw_wry;\n"
                    "pub(crate) fn render() {\n"
                    "    let _ = wry\n"
                    "        :: WebViewBuilder::new();\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/services/catalog/ui_dep.rs:1: services-ui-framework:",
            result.stdout,
        )
        self.assertIn(
            "gpui_kit is not allowed in services; services must stay UI-framework-neutral",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/catalog/ui_dep.rs:2: services-ui-framework:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/catalog/ui_dep.rs:3: services-ui-framework:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/catalog/ui_dep.rs:4: services-ui-framework:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/catalog/ui_dep.rs:5: services-ui-framework:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/services/catalog/ui_dep.rs:7: services-ui-framework:",
            result.stdout,
        )
        self.assertNotIn("ui_framework_test.rs", result.stdout)
        self.assertNotIn("catalog/clean.rs", result.stdout)
        self.assertIn("6 violation(s)", result.stdout)

    def test_state_referencing_ui_modules_fails(self):
        root = self.write_fixture(
            {
                f"{UI}/state/home_state/derive.rs": (
                    "use crate::pages::home::HomeDerivationInputs;\n"
                    "use crate::components::hero::HeroSlide;\n"
                    "use crate::services::MediaRef;\n"
                    "use super::super::pages::home;\n"
                    "pub(crate) fn clean(value: &HeroSlide) -> &HeroSlide {\n"
                    "    value\n"
                    "}\n"
                    "\n"
                    "#[cfg(test)]\n"
                    "mod tests {\n"
                    "    use crate::pages::home::HomeDerivationInputs;\n"
                    "}\n"
                ),
                f"{UI}/state/other.rs": (
                    "use crate::components::states::LoadState;\n"
                    "use crate::state::watchlist_state::WatchlistTab;\n"
                    "use crate::services::MediaFlow;\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/state/home_state/derive.rs:1: state-to-ui:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/home_state/derive.rs:2: state-to-ui:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/home_state/derive.rs:4: state-to-ui:",
            result.stdout,
        )
        self.assertNotIn("derive.rs:10:", result.stdout)
        self.assertIn(
            f"{UI}/state/other.rs:1: state-to-ui:",
            result.stdout,
        )
        self.assertNotIn("other.rs:2:", result.stdout)
        self.assertNotIn("other.rs:3:", result.stdout)
        self.assertIn("4 violation(s)", result.stdout)

    def test_state_to_ui_covers_grouped_split_bare_modules_and_allows_internal(self):
        root = self.write_fixture(
            {
                f"{UI}/state/clean_state.rs": (
                    "use crate::{services::MediaRef, state::load_state::LoadState};\n"
                    "use super::{super::services::MediaFlow};\n"
                    "use super::sibling::Thing;\n"
                    "use gpui_kit::{Context, Window};\n"
                    "use std::{collections::HashMap, path::PathBuf};\n"
                    "pub(crate) fn clean() {\n"
                    '    let _ = services::catalog::normalize("x");\n'
                    "    let _ = state::load_state::LoadState::default();\n"
                    "    let _ = std::mem::take(&mut 0);\n"
                    "}\n"
                ),
                f"{UI}/state/bad_state.rs": (
                    "use crate::{pages::home::HomeView};\n"
                    "use super::super::{components::hero::HeroSlide};\n"
                    "use crate\n"
                    "    ::navigation::Page;\n"
                    "use crate::theme::{apply};\n"
                    "use crate::{player_shell::Shell, player_snapshot::Snap};\n"
                    "use crate::persistence::Queue;\n"
                    "use crate::accessors::View;\n"
                    "use crate::{app::VistoraView, app_boot::Boot};\n"
                    "pub(crate) fn bad() {\n"
                    "    let _ = components::hero::render();\n"
                    "    let _ = app_boot::controllers::new_view();\n"
                    "}\n"
                    "#[cfg(test)]\n"
                    "mod tests {\n"
                    "    use crate::pages::home::HomeView;\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("clean_state.rs", result.stdout)
        self.assertIn(
            f"{UI}/state/bad_state.rs:1: state-to-ui: "
            "crate::pages is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:2: state-to-ui: "
            "super::super::components is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:4: state-to-ui: "
            "crate::navigation is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:5: state-to-ui: "
            "crate::theme is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:6: state-to-ui: "
            "crate::player_shell is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:6: state-to-ui: "
            "crate::player_snapshot is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:7: state-to-ui: "
            "crate::persistence is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:8: state-to-ui: "
            "crate::accessors is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:9: state-to-ui: "
            "crate::app is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:9: state-to-ui: "
            "crate::app_boot is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:11: state-to-ui: "
            "components is not allowed in state",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/bad_state.rs:12: state-to-ui: "
            "app_boot is not allowed in state",
            result.stdout,
        )
        self.assertNotIn("bad_state.rs:16:", result.stdout)
        self.assertIn("12 violation(s)", result.stdout)

    def test_components_referencing_pages_fails(self):
        root = self.write_fixture(
            {
                f"{UI}/components/search_panel.rs": (
                    "use crate::pages::search::{RecentHandler, SearchState};\n"
                    "use crate::state::search_state::SearchState;\n"
                    "use super::pages::home::render;\n"
                    "use super::super::pages::home::HomeRenderInputs;\n"
                ),
                f"{UI}/components/clean.rs": (
                    "use crate::components::controls::panel;\n"
                    "use crate::state::home_state::HomeDerivations;\n"
                    "use crate::services::MediaRef;\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/components/search_panel.rs:1: components-to-pages:",
            result.stdout,
        )
        self.assertNotIn("search_panel.rs:2:", result.stdout)
        self.assertIn(
            f"{UI}/components/search_panel.rs:3: components-to-pages:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/search_panel.rs:4: components-to-pages:",
            result.stdout,
        )
        self.assertNotIn("clean.rs:", result.stdout)
        self.assertIn("3 violation(s)", result.stdout)

    def test_components_grouped_split_and_bare_pages_paths_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/components/clean.rs": (
                    "use crate::{components::controls, services::MediaRef, "
                    "state::home_state::HomeDerivations};\n"
                    "use super::{super::services::MediaFlow};\n"
                    "pub(crate) fn clean() {\n"
                    "    let _ = state::load_state::LoadState::default();\n"
                    "}\n"
                ),
                f"{UI}/components/search_panel.rs": (
                    "use crate::{pages::{home::render as home_render}};\n"
                    "use crate\n"
                    "    :: pages::search::SearchState;\n"
                    "use super::{super::{pages::home::HomeRenderInputs}};\n"
                    "pub(crate) fn bad() {\n"
                    "    let _ = pages::home::render();\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("clean.rs", result.stdout)
        self.assertIn(
            f"{UI}/components/search_panel.rs:1: components-to-pages: "
            "crate::pages is not allowed in components",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/search_panel.rs:3: components-to-pages: "
            "crate::pages is not allowed in components",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/search_panel.rs:4: components-to-pages: "
            "super::super::pages is not allowed in components",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/search_panel.rs:6: components-to-pages: "
            "pages is not allowed in components",
            result.stdout,
        )
        self.assertIn("4 violation(s)", result.stdout)

    def test_components_reading_process_env_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/components/hero.rs": (
                    "pub(crate) fn value() -> Option<String> {\n"
                    '    std::env::var("VISTORA_REDUCE_MOTION").ok()\n'
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/components/hero.rs:2: ui-env:",
            result.stdout,
        )
        self.assertIn("1 violation(s)", result.stdout)

    def test_raw_color_literal_outside_theme_fails(self):
        root = self.write_fixture(
            {
                f"{UI}/components/hero.rs": (
                    "pub(crate) fn color() -> u32 {\n"
                    "    rgb(0x112233)\n"
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/components/hero.rs:2: theme-literal:",
            result.stdout,
        )
        self.assertIn("1 violation(s)", result.stdout)

    def test_ui_env_and_io_paths_are_restricted_with_boot_exception(self):
        root = self.write_fixture(
            {
                f"{UI}/lib.rs": (
                    "use std::env;\n"
                    "use std::io::IsTerminal as _;\n"
                    "pub fn run() {\n"
                    '    let _ = std::env::var_os("X");\n'
                    "    let _ = std::io::stderr().is_terminal();\n"
                    "}\n"
                ),
                f"{UI}/app_boot.rs": (
                    "use std::env::var;\n"
                    "pub(crate) fn boot() -> Option<String> {\n"
                    '    var("X").ok()\n'
                    "}\n"
                ),
                f"{UI}/app_helpers/helper.rs": (
                    "use std::{\n"
                    "    env,\n"
                    "    fs,\n"
                    "};\n"
                    "\n"
                    "pub(crate) fn bad() {\n"
                    "    let _ = std::\n"
                    '        env::var("X");\n'
                    "    let _ = std::process::id();\n"
                    "    let _ = std::io::empty();\n"
                    '    let _ = ureq::get("https://example.com");\n'
                    '    let _ = std::net::TcpStream::connect("127.0.0.1:80");\n'
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("lib.rs:", result.stdout)
        self.assertNotIn("app_boot.rs:", result.stdout)
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:2: ui-env: std::env is only allowed "
            "at the boot boundary (lib.rs/app_boot.rs)",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:3: app-io-boundary: std::fs",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:8: ui-env:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:9: app-io-boundary: std::process",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:10: app-io-boundary: std::io",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:11: app-io-boundary: ureq",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/app_helpers/helper.rs:12: app-io-boundary: std::net",
            result.stdout,
        )
        self.assertIn("7 violation(s)", result.stdout)

    def test_ui_env_io_sleep_and_probes_skip_services_tests_and_core(self):
        root = self.write_fixture(
            {
                "crates/playr/src/core.rs": (
                    "use std::env;\n"
                    "use std::fs;\n"
                    "pub(crate) fn core(path: &std::path::Path) {\n"
                    "    let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    let _ = path.exists();\n"
                    "}\n"
                ),
                f"{UI}/services/system/hooks.rs": (
                    "use std::{env, fs, io, net, process, thread};\n"
                    "pub(crate) fn service(path: &std::path::Path) {\n"
                    '    let _ = env::var("X");\n'
                    '    let _ = fs::read("x");\n'
                    "    let _ = io::empty();\n"
                    '    let _ = net::TcpStream::connect("127.0.0.1:80");\n'
                    "    let _ = process::id();\n"
                    "    let _ = thread::sleep(std::time::Duration::from_millis(1));\n"
                    '    let _ = ureq::get("https://example.com");\n'
                    "    let _ = path.exists();\n"
                    "}\n"
                ),
                f"{UI}/state/mod.rs": (
                    '#[cfg(feature = "vistora-tests")]\n'
                    "mod hooks;\n"
                ),
                f"{UI}/state/hooks.rs": (
                    "use std::{env, fs, io, net, process, thread};\n"
                    "pub(crate) fn hook(path: &std::path::Path) {\n"
                    '    let _ = env::var("X");\n'
                    '    let _ = fs::read("x");\n'
                    "    let _ = io::empty();\n"
                    '    let _ = net::TcpStream::connect("127.0.0.1:80");\n'
                    "    let _ = process::id();\n"
                    "    let _ = thread::sleep(std::time::Duration::from_millis(1));\n"
                    '    let _ = ureq::get("https://example.com");\n'
                    "    let _ = path.exists();\n"
                    "}\n"
                ),
                f"{UI}/app_helpers/helper.rs": (
                    "pub(crate) fn clean() {}\n"
                    "\n"
                    "#[cfg(test)]\n"
                    "mod tests {\n"
                    "    use std::env;\n"
                    "    fn later(path: &std::path::Path) {\n"
                    '        let _ = env::var("X");\n'
                    '        let _ = std::fs::read("x");\n'
                    "        let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "        let _ = path.exists();\n"
                    "    }\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("0 violation(s)", result.stdout)

    def test_ui_io_rule_covers_all_forbidden_modules_and_boot_edge(self):
        root = self.write_fixture(
            {
                f"{UI}/app_boot.rs": (
                    "pub(crate) fn boot() {\n"
                    "    let _ = std::io::stderr();\n"
                    "}\n"
                ),
                f"{UI}/lib.rs": (
                    "pub fn run() {\n"
                    '    let _ = std::fs::read("x");\n'
                    "    let _ = std::process::id();\n"
                    '    let _ = ureq::get("https://example.com");\n'
                    "    let _ = std::net::TcpStream::connect(\"127.0.0.1:80\");\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/app_boot.rs:2: app-io-boundary: std::io",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/lib.rs:2: app-io-boundary: std::fs",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/lib.rs:3: app-io-boundary: std::process",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/lib.rs:4: app-io-boundary: ureq",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/lib.rs:5: app-io-boundary: std::net",
            result.stdout,
        )
        self.assertIn("5 violation(s)", result.stdout)

    def test_ui_thread_sleep_bans_direct_grouped_split_and_imported_forms(self):
        root = self.write_fixture(
            {
                f"{UI}/app_helpers/sleep.rs": (
                    "use std::thread::{self, sleep};\n"
                    "use std::thread::panicking;\n"
                    "use std::{thread::sleep as nap, thread::spawn};\n"
                    "use std::thread as thr;\n"
                    "use std::thread;\n"
                    "\n"
                    "pub(crate) fn bad() {\n"
                    "    std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    std::\n"
                    "        thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    thr::sleep(std::time::Duration::from_millis(1));\n"
                    "    let _ = std::thread::panicking();\n"
                    "    let _ = std::thread::spawn(|| {});\n"
                    "    let _ = panicking();\n"
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        for line in (1, 3, 8, 10, 11, 12):
            self.assertIn(
                f"{UI}/app_helpers/sleep.rs:{line}: ui-sleep:",
                result.stdout,
            )
        for line in (2, 4, 5, 13, 14, 15):
            self.assertNotIn(f"sleep.rs:{line}:", result.stdout)
        self.assertIn("thread::sleep is not allowed", result.stdout)
        self.assertIn("6 violation(s)", result.stdout)

    def test_ui_path_probe_calls_are_banned_without_blocking_other_calls(self):
        root = self.write_fixture(
            {
                f"{UI}/components/probe.rs": (
                    "use std::path::Path;\n"
                    "\n"
                    "pub(crate) fn probes(path: &Path) -> bool {\n"
                    "    let _ = path.display();\n"
                    "    let _ = path.extension();\n"
                    "    let _ = path.is_dir();\n"
                    '    let _ = Path::new("x");\n'
                    "    let _ = path.exists();\n"
                    "    let _ = path.is_file();\n"
                    "    let _ = path\n"
                    "        .metadata();\n"
                    "    path.exists()\n"
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        for line in (8, 9, 11, 12):
            self.assertIn(
                f"{UI}/components/probe.rs:{line}: ui-path-probe:",
                result.stdout,
            )
        for line in (1, 2, 3, 4, 5, 6, 7, 10):
            self.assertNotIn(f"probe.rs:{line}:", result.stdout)
        self.assertIn("4 violation(s)", result.stdout)

    def test_raw_color_numeric_calls_and_struct_literals_fail(self):
        root = self.write_fixture(
            {
                f"{UI}/components/colors.rs": (
                    "pub(crate) fn colors() {\n"
                    "    rgb(0x112233);\n"
                    "    RGB(0XABCDEF);\n"
                    "    rgba(255, 0, 0, 0.5);\n"
                    "    hsl(120, 100%, 50%);\n"
                    "    hsla(120.0, 1.0, 0.5, 1.0);\n"
                    "    gpui_kit::rgb (0x080706);\n"
                    "    rgb(\n"
                    "        0x080706,\n"
                    "    );\n"
                    "    Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };\n"
                    "    gpui_kit::Hsla {\n"
                    "        h: 0.0,\n"
                    "        s: 0.0,\n"
                    "        l: 0.0,\n"
                    "        a: 1.0,\n"
                    "    };\n"
                    "    rgb(0);\n"
                    "    rgba(.5, .5, .5, .5);\n"
                    "}\n"
                )
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        expected_lines = (2, 3, 4, 5, 6, 7, 8, 11, 12, 18, 19)
        for line in expected_lines:
            self.assertIn(
                f"{UI}/components/colors.rs:{line}: theme-literal:",
                result.stdout,
            )
        self.assertIn("raw color literal", result.stdout)
        self.assertIn("11 violation(s)", result.stdout)

    def test_raw_color_identifier_arguments_types_imports_strings_and_theme_pass(self):
        root = self.write_fixture(
            {
                f"{UI}/components/color_tokens.rs": (
                    "use gpui_kit::{Hsla, Rgba};\n"
                    "use gpui_kit::Hsla as _;\n"
                    "\n"
                    "const HUE: f32 = 0.5;\n"
                    "\n"
                    "pub(crate) fn rgb(foreground: gpui_kit::Hsla) -> gpui_kit::Hsla {\n"
                    "    let _: gpui_kit::Hsla = foreground;\n"
                    "    let _ = rgb(PLAYER_BAR_SCRIM);\n"
                    "    let _ = rgb(COLORS[index]);\n"
                    "    let _ = rgb(HERO_SCRIM, alpha);\n"
                    "    let _ = hsl(HUE, SATURATION, LIGHTNESS);\n"
                    "    let _ = hsla(PLAYER_BAR_SCRIM);\n"
                    "    let _ = Rgba { r: RED, g: GREEN, b: BLUE, a: ALPHA };\n"
                    "    let _ = Hsla { h: HUE, s: SAT, l: LIGHT, a: ALPHA };\n"
                    '    let _ = "rgb(0x112233)";\n'
                    "    // rgba(1.0, 2.0, 3.0, 0.5)\n"
                    "    // Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }\n"
                    "    foreground\n"
                    "}\n"
                ),
                f"{UI}/theme.rs": (
                    "pub(crate) fn theme() -> u32 {\n"
                    "    let _ = rgb(0x080706);\n"
                    "    let _ = rgba(255, 0, 0, 0.5);\n"
                    "    let _ = Hsla { h: 0.0, s: 0.0, l: 0.0, a: 1.0 };\n"
                    "    0\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("architecture: OK", result.stdout)
        self.assertIn("0 violation(s)", result.stdout)

    def test_inline_feature_and_any_test_only_items_are_skipped(self):
        root = self.write_fixture(
            {
                f"{UI}/state/hooks.rs": (
                    "pub(crate) fn production_clean() {}\n"
                    "\n"
                    "#[cfg(test)]\n"
                    "mod tests {\n"
                    "    use crate::pages::home::HomeView;\n"
                    "    fn hidden(path: &std::path::Path) {\n"
                    '        let _ = std::env::var("X");\n'
                    '        let _ = std::fs::read("x");\n'
                    "        let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "        let _ = path.exists();\n"
                    "    }\n"
                    "}\n"
                    "\n"
                    '#[cfg(feature = "vistora-tests")]\n'
                    "pub(crate) mod feature_seams {\n"
                    "    pub(crate) fn env_io(path: &std::path::Path) {\n"
                    '        let _ = std::env::var("X");\n'
                    '        let _ = std::fs::read("x");\n'
                    "        let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "        let _ = path.exists();\n"
                    '        let _ = playr::backend::release::parse("S01E02");\n'
                    "        use crate::pages::home::HomeView;\n"
                    "    }\n"
                    "}\n"
                    "\n"
                    '#[cfg(any(test, feature = "vistora-tests"))]\n'
                    "pub(crate) fn hidden_seam(path: &std::path::Path) {\n"
                    '    let _ = std::env::var("X");\n'
                    '    let _ = std::fs::read("x");\n'
                    "    let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    let _ = path.exists();\n"
                    "    use crate::components::hero::HeroSlide;\n"
                    "}\n"
                    "\n"
                    '#[cfg(feature = "frontend-api")]\n'
                    "pub(crate) fn production_feature_sibling(path: &std::path::Path) {\n"
                    '    let _ = std::env::var("Y");\n'
                    '    let _ = std::fs::read("x");\n'
                    "    let _ = std::thread::sleep(std::time::Duration::from_millis(1));\n"
                    "    let _ = path.exists();\n"
                    "    use crate::pages::home::HomeView;\n"
                    "}\n"
                    "\n"
                    "#[cfg(not(test))]\n"
                    "pub(crate) fn production_not_test_sibling() {\n"
                    '    let _ = playr::backend::release::parse("S01E02");\n'
                    "}\n"
                    "\n"
                    '#[cfg(any(test, feature = "other"))]\n'
                    "pub(crate) fn production_any_other_sibling() {\n"
                    '    let _ = std::env::var("Z");\n'
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        for line in (5, 7, 8, 9, 10, 17, 18, 19, 20, 21, 22, 28, 29, 30, 31, 32):
            self.assertNotIn(f"hooks.rs:{line}:", result.stdout)
        self.assertIn(
            f"{UI}/state/hooks.rs:37: ui-env:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/hooks.rs:38: app-io-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/hooks.rs:39: ui-sleep:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/hooks.rs:40: ui-path-probe:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/hooks.rs:41: state-to-ui:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/hooks.rs:46: ui-crate-boundary:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/state/hooks.rs:51: ui-env:",
            result.stdout,
        )
        self.assertIn("7 violation(s)", result.stdout)

    def test_theme_literal_scope_still_covers_services_and_test_only_files(self):
        root = self.write_fixture(
            {
                f"{UI}/services/system/color.rs": (
                    "pub(crate) fn color() -> u32 {\n"
                    "    rgb(0x112233)\n"
                    "}\n"
                ),
                f"{UI}/components/mod.rs": (
                    "#[cfg(test)]\n"
                    "mod color_tests;\n"
                ),
                f"{UI}/components/color_tests.rs": (
                    "pub(crate) fn color() -> u32 {\n"
                    "    rgba(1.0, 2.0, 3.0, 0.5)\n"
                    "}\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f"{UI}/services/system/color.rs:2: theme-literal:",
            result.stdout,
        )
        self.assertIn(
            f"{UI}/components/color_tests.rs:2: theme-literal:",
            result.stdout,
        )
        self.assertIn("2 violation(s)", result.stdout)

    def test_unguarded_workspace_member_crate_fails(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[workspace]\n"
                    'members = ["crates/vistora", "crates/other"]\n'
                ),
                f"{UI}/lib.rs": "pub(crate) fn guarded() {}\n",
                "crates/other/src/lib.rs": "pub(crate) fn unguarded() {}\n",
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("architecture: FAILED", result.stdout)
        self.assertIn(
            "crates/other:1: unguarded-workspace-member: "
            "workspace member crates/other has no explicit architecture rules",
            result.stdout,
        )
        self.assertNotIn(f"{UI}/lib.rs", result.stdout)
        self.assertIn("1 violation(s)", result.stdout)

    def test_unguarded_crate_directory_without_manifest_fails(self):
        root = self.write_fixture(
            {
                "crates/newcrate/src/lib.rs": "pub(crate) fn unguarded() {}\n",
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "crates/newcrate:1: unguarded-workspace-member: "
            "workspace member crates/newcrate has no explicit architecture rules",
            result.stdout,
        )
        self.assertIn("1 violation(s)", result.stdout)

    def test_implicit_path_dependency_outside_crates_fails(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[package]\n"
                    'name = "playr"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[workspace]\n"
                    "members = []\n"
                    "\n"
                    "[dependencies]\n"
                    'helper = { path = "third_party/helper" }\n'
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "third_party/helper:1: unguarded-workspace-member: "
            "workspace member third_party/helper has no explicit architecture rules",
            result.stdout,
        )
        self.assertNotIn(".:1: unguarded-workspace-member", result.stdout)
        self.assertIn("1 violation(s)", result.stdout)

    def test_transitive_implicit_path_dependency_fails(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[package]\n"
                    'name = "playr"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[workspace]\n"
                    "members = []\n"
                    "\n"
                    "[dependencies]\n"
                    'mid = { path = "third_party/mid" }\n'
                ),
                "third_party/mid/Cargo.toml": (
                    "[package]\n"
                    'name = "mid"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[dependencies]\n"
                    'leaf = { path = "../leaf" }\n'
                ),
                "third_party/leaf/Cargo.toml": (
                    "[package]\n"
                    'name = "leaf"\n'
                    'version = "0.1.0"\n'
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        for member in ("third_party/leaf", "third_party/mid"):
            self.assertIn(
                f"{member}:1: unguarded-workspace-member:",
                result.stdout,
            )
        self.assertIn("2 violation(s)", result.stdout)

    def test_implicit_path_dependencies_scan_dev_build_and_target_tables(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[package]\n"
                    'name = "playr"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[workspace]\n"
                    "members = []\n"
                    "\n"
                    "[dev-dependencies]\n"
                    'dev_helper = { path = "third_party/dev_helper" }\n'
                    "\n"
                    "[build-dependencies]\n"
                    'build_helper = { path = "third_party/build_helper" }\n'
                    "\n"
                    "[target.'cfg(unix)'.dependencies]\n"
                    'unix_helper = { path = "third_party/unix_helper" }\n'
                    "\n"
                    "[target.'cfg(windows)'.dev-dependencies]\n"
                    'windows_dev = { path = "third_party/windows_dev" }\n'
                    "\n"
                    '[target.\'cfg(target_arch = "wasm32")\'.build-dependencies]\n'
                    'wasm_build = { path = "third_party/wasm_build" }\n'
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        expected = (
            "third_party/build_helper",
            "third_party/dev_helper",
            "third_party/unix_helper",
            "third_party/wasm_build",
            "third_party/windows_dev",
        )
        for member in expected:
            self.assertIn(
                f"{member}:1: unguarded-workspace-member:",
                result.stdout,
            )
        self.assertIn("5 violation(s)", result.stdout)

    def test_workspace_inherited_path_dependency_is_discovered(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[workspace]\n"
                    'members = ["crates/vistora"]\n'
                    "\n"
                    "[workspace.dependencies]\n"
                    'helper = { path = "third_party/helper" }\n'
                ),
                "crates/vistora/Cargo.toml": (
                    "[package]\n"
                    'name = "vistora"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[dependencies]\n"
                    "helper = { workspace = true }\n"
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "third_party/helper:1: unguarded-workspace-member: "
            "workspace member third_party/helper has no explicit architecture rules",
            result.stdout,
        )
        self.assertNotIn(
            "crates/vistora/third_party/helper",
            result.stdout,
        )
        self.assertIn("1 violation(s)", result.stdout)

    def test_excluded_path_dependencies_are_not_reported(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[package]\n"
                    'name = "playr"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[workspace]\n"
                    "members = []\n"
                    'exclude = ["third_party/helper", "vendor/ignored_*"]\n'
                    "\n"
                    "[dependencies]\n"
                    'helper = { path = "third_party/helper" }\n'
                    'ignored = { path = "vendor/ignored_crate" }\n'
                    'outside = { path = "../outside" }\n'
                    'kept = { path = "vendor/kept" }\n'
                ),
            }
        )
        result = self.run_guard(root)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            "vendor/kept:1: unguarded-workspace-member:",
            result.stdout,
        )
        self.assertNotIn("third_party/helper", result.stdout)
        self.assertNotIn("ignored_crate", result.stdout)
        self.assertNotIn("../outside", result.stdout)
        self.assertIn("1 violation(s)", result.stdout)

    def test_invalid_implicit_member_manifest_reports_error(self):
        root = self.write_fixture(
            {
                "Cargo.toml": (
                    "[package]\n"
                    'name = "playr"\n'
                    'version = "0.1.0"\n'
                    "\n"
                    "[dependencies]\n"
                    'helper = { path = "third_party/helper" }\n'
                ),
                "third_party/helper/Cargo.toml": "[package\n",
            }
        )
        result = self.run_guard(root)
        self.assertEqual(result.returncode, 2)
        self.assertIn("architecture: error: cannot read", result.stderr)
        self.assertIn("third_party/helper/Cargo.toml", result.stderr)


if __name__ == "__main__":
    unittest.main()
