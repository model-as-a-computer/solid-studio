"""Exercise the launcher without starting a build or touching user projects."""

import importlib.util
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

import jit_deps
import studio_layout

spec = importlib.util.spec_from_file_location("solid_jit", Path(__file__).with_name("solid-jit.py"))
launcher = importlib.util.module_from_spec(spec)
spec.loader.exec_module(launcher)


class LauncherTests(unittest.TestCase):
    def test_coverage_includes_repeated_controls_and_rejects_incomplete_lists(self):
        import verify_controls
        with tempfile.TemporaryDirectory() as base:
            source = Path(base)
            (source / "ui_dsl.rs").write_text("single := TextInput{}")
            panels = source / "ui_dsl"
            panels.mkdir()
            panel = panels / "hub.rs"
            template = "let Row = ButtonFlat{}\n$( $cad := Row{} )+\n"
            panel.write_text(template + "studio_hub_panel! { cad: [cad_0, cad_1] }")
            self.assertEqual(verify_controls.layout_widgets(source),
                             ({"single": "TextInput", "cad_0": "Row", "cad_1": "Row"},
                              {"Row": "ButtonFlat"}))
            for broken in ["", "unknown: [cad_0]", "cad: [single]", "cad: [cad_0, cad_0]"]:
                panel.write_text(template + "studio_hub_panel! { " + broken + " }")
                with self.assertRaises(ValueError):
                    verify_controls.layout_widgets(source)

    def test_only_clean_empty_filter_is_skippable(self):
        clean = [
            "running 0 tests",
            "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
            "error: no test matched 'empty'",
        ]
        self.assertTrue(launcher.filtered_empty(87, clean))
        for status, transcript in [
            (1, clean), (87, clean[:1]), (87, clean + ["link failed"]),
            (87, ["error: compilation failed", *clean]), (87, ["running 1 test", *clean]),
            (87, [*clean[:1], "test result: FAILED", clean[-1]]),
        ]:
            self.assertFalse(launcher.filtered_empty(status, transcript))

    def test_every_load_spelling_writes_to_a_copy(self):
        with tempfile.TemporaryDirectory() as base:
            root = Path(base)
            for i, folder in enumerate(("part.solidproj", "part", "Upper.SOLIDPROJ", "space 名.solidproj")):
                project = root / folder
                project.mkdir()
                manifest = project / "project.json"
                manifest.write_text("original")
                target = manifest if i % 2 else project
                workspace = root / str(i)
                args = ["--load", str(target)] if i < 2 else ["--load=" + str(target)]
                actual = launcher.normalize_load(args)
                launcher.isolate_projects(actual, workspace)
                copy = Path(actual[1])
                self.assertTrue(copy.is_relative_to(workspace / "projects"))
                (copy / "project.json").write_text("saved")
                self.assertEqual(manifest.read_text(), "original")

    def test_linked_input_or_missing_path_fails_before_capture(self):
        with tempfile.TemporaryDirectory() as base:
            root = Path(base)
            project = root / "input.solidproj"
            project.mkdir()
            (project / "link").symlink_to("missing")
            with self.assertRaises(RuntimeError):
                launcher.isolate_projects(["--load", str(project)], root / "test")
        for args in (["--load="], ["--load"], ["--load", "--mode"]):
            with self.assertRaises(RuntimeError):
                launcher.normalize_load(args)

    def test_strict_mode_has_no_fixture_or_helper_fallback(self):
        args = SimpleNamespace(strict=True, no_step=False, no_ccx=False, robot=None,
                               test="all", walkthrough=None)
        with self.assertRaisesRegex(RuntimeError, "robot"):
            launcher.check_strict(args)
        args.robot = Path(".")
        for key in ("no_step", "no_ccx"):
            with mock.patch.object(args, key, True), self.assertRaises(RuntimeError):
                launcher.check_strict(args)
        args.walkthrough = Path(".")
        with mock.patch.object(launcher.shutil, "which", return_value=None):
            with self.assertRaisesRegex(RuntimeError, "sips"):
                launcher.check_strict(args)

    def test_dependency_records_need_unique_checksums(self):
        with tempfile.TemporaryDirectory() as base:
            lock = Path(base) / "Cargo.lock"
            record = ('[[package]]\nname = "example"\nversion = "1.0.1"\n'
                      'source = "registry+https://github.com/rust-lang/crates.io-index"\n')
            lock.write_text(record)
            with self.assertRaises(ValueError):
                jit_deps.registry_packages(lock)
            lock.write_text((record + 'checksum = "' + '7' * 64 + '"\n') * 2)
            with self.assertRaises(ValueError):
                jit_deps.registry_packages(lock)

    def test_engine_layout_uses_workspace_members_and_aliases(self):
        text = ('[workspace]\nmembers = [\n    "studio",\n    "shared/solid-fab",\n'
                '    "engine/crates/solid-cli",\n]\n[workspace.dependencies]\n'
                'solid-cli = { path = "engine/crates/solid-cli" }\n')
        result = studio_layout.engine_manifest(text)
        self.assertNotIn("studio", result)
        self.assertNotIn("shared/", result)
        self.assertEqual(result.count('"crates/solid-cli"'), 2)


if __name__ == "__main__":
    unittest.main()
