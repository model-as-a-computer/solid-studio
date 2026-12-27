"""Exercise the launcher without starting a build or touching user projects."""

import hashlib
import importlib.util
import zipfile
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

import jit_deps
import studio_layout
import prepare_handoff
import verify_handoff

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

    def test_zip_instructions_link_to_the_reviewed_files_from_archive_root(self):
        source = "[Guide](index.html#review) · [原文](../../product/PRD_AND_ADR.md)"
        expected = ("[Guide](solidworks/docs/verification/studio-v3/index.html#review)"
                    " · [原文](solidworks/docs/product/PRD_AND_ADR.md)")
        self.assertEqual(verify_handoff.evidence_guide(source.encode()).decode(), expected)
        for bad in ("/outside.txt", "../../../../outside", "file:demo", "https://example.com", r"a\b"):
            with self.assertRaises(ValueError):
                verify_handoff.evidence_guide(f"[page]({bad})".encode())

    def test_offline_review_round_trip_and_rejection(self):
        with tempfile.TemporaryDirectory() as base:
            folder = Path(base)
            guide = b"Local [review](index.html#release) only"
            index = "docs/verification/studio-v3/"
            files = {
                "tools/verify_handoff.py": Path(verify_handoff.__file__).read_bytes(),
                index + "HANDOFF.zh-CN.md": guide,
                index + "index.html": b"<h1>Release</h1>",
                ".gitignore": b"/dist/",
            }
            sources = prepare_handoff.encode({k: hashlib.sha256(v).hexdigest() for k, v in files.items()})
            payload = {"solidworks/" + k: v for k, v in files.items()}
            payload["solidworks/" + index + "sources.json"] = sources
            plan = dict(schema=1, mode="review-only", kind="evidence", cached_sources={},
                        prior_sha256={}, verified_sources_sha256=hashlib.sha256(sources).hexdigest())
            bundle = folder / "offline.zip"
            prepare_handoff.pack(bundle, dict(payload), plan, guide)
            target = folder / "unpacked"
            with zipfile.ZipFile(bundle) as package:
                package.extractall(target)
            entries, checked = verify_handoff.check_folder(target)
            self.assertEqual(checked, plan)
            self.assertEqual((target / "README.zh-CN.md").read_bytes(), verify_handoff.evidence_guide(guide))
            self.assertEqual((target / verify_handoff.GUIDE).read_bytes(), guide)
            with self.assertRaisesRegex(ValueError, "instructions changed"):
                prepare_handoff.pack(folder / "wrong-guide.zip", dict(payload), plan, b"changed")
            self.assertEqual(entries["solidworks/.gitignore"], hashlib.sha256(b"/dist/").hexdigest())
            extra = target / "extra"
            extra.write_text("extra")
            with self.assertRaisesRegex(ValueError, "Unexpected entry"):
                verify_handoff.check_folder(target)
            extra.unlink()
            changed = target / "solidworks/.gitignore"
            changed.write_text("new")
            with self.assertRaisesRegex(ValueError, "changed payload"):
                verify_handoff.check_folder(target)
            changed.unlink()
            changed.symlink_to("missing")
            with self.assertRaisesRegex(ValueError, "Link"):
                verify_handoff.check_folder(target)
            # Even a new, internally consistent ZIP index cannot replace a pinned file
            # or inject another source outside the recorded source inventory.
            for i, name in enumerate(["solidworks/.gitignore", "solidworks/extra.rs"]):
                with self.assertRaises(ValueError):
                    prepare_handoff.pack(folder / f"altered{i}.zip", {**payload, name: b"changed"}, plan, guide)
            with self.assertRaisesRegex(ValueError, "verification plan"):
                prepare_handoff.pack(folder / "historical.zip", dict(payload),
                                     dict(plan, verified_sources_sha256="0" * 64), guide)

    def test_unsafe_review_paths_are_not_file_names(self):
        for name in ["", ".", "../file", "//root", "a/./b", "a//b", "a/../b", "a.", "b /c",
                     r"C:\Windows", "a:b", "a\rb"]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                verify_handoff.relative(name)

    def test_known_converter_override_selects_the_same_runtime_as_bin(self):
        with tempfile.TemporaryDirectory(prefix="工作站 with spaces ") as tmp:
            root = Path(tmp)
            shipped = root / "bin" / "solid-occt-cli"
            shipped.parent.mkdir()
            shipped.write_bytes(b"test converter")
            shipped.chmod(0o700)
            custom = root / "other"
            custom.write_bytes(b"unrelated converter")
            custom.chmod(0o700)
            libs = root / "private lib"
            libs.mkdir()
            installed = root / "installed"
            installed.mkdir()

            def select(override, *, provided=None, linked=None):
                with tempfile.TemporaryDirectory(dir=root) as work:
                    session = Path(work)
                    (session / "bin").mkdir()
                    with mock.patch.dict(jit_deps.os.environ, SOLID_OCCT_CLI=str(override)), \
                            mock.patch.object(jit_deps.sys, "platform", "darwin"), \
                            mock.patch.object(jit_deps.platform, "machine", return_value="arm64"), \
                            mock.patch.object(jit_deps, "MAC_ARM64_STEP_SHA256", jit_deps.sha256(shipped)), \
                            mock.patch.object(jit_deps, "linked_occt_libraries", return_value=linked), \
                            mock.patch.object(jit_deps, "mac_libraries", return_value=libs) as load, \
                            mock.patch.object(jit_deps, "info"), \
                            mock.patch.object(jit_deps, "preflight_step") as probe:
                        path, key = jit_deps.step_helper(root, session, root, True, provided, {})
                        probe.assert_called_once()
                        self.assertIs(probe.call_args.args[-1], load.called)
                        if load.called:
                            load.assert_called_once_with(session, root, True)
                        link = session / "bin" / "occt-runtime"
                        return load.called, link.resolve() if link.exists() else None, path.read_bytes(), key

            ordinary = select("")
            self.assertEqual(ordinary[:2], (True, libs.resolve()))
            self.assertEqual(ordinary, select(shipped))
            self.assertEqual(select(custom)[:3], (False, None, custom.read_bytes()))
            self.assertEqual(select(shipped, provided=installed)[:2], (False, installed.resolve()))
            self.assertEqual(select(shipped, linked=installed)[:2], (False, None))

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
