"""Tests for the field reader and SMFD writer. No solver or installed runtime needed."""
import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import run_m02_3d_batch as batch


class RuntimeTest(unittest.TestCase):
    def test_runtime_probe_requires_real_version_and_every_command(self):
        import subprocess
        with patch.dict(batch.os.environ, {"SOLID_FOAM_CLI": "/Applications/Foam tools/openfoam"}), \
             patch.object(batch.subprocess, "run") as run:
            for status, result in ((1, "SOLID_RUNTIME=Darwin,arm64,v2612"),
                                   (0, ""), (0, "SOLID_RUNTIME=Darwin,arm64,"),
                                   (0, "SOLID_RUNTIME=Darwin,x86_64,v2612")):
                run.return_value = subprocess.CompletedProcess([], status, result, "")
                with self.assertRaises(RuntimeError):
                    batch.probe_runtime()
            run.return_value = subprocess.CompletedProcess([], 0, "Banner\nSOLID_RUNTIME=Darwin,arm64,v2612\n", "")
            self.assertEqual(batch.probe_runtime(), "OpenFOAM v2612")
            command = run.call_args.args[0]
            self.assertEqual(command[:2], ["/Applications/Foam tools/openfoam", "-c"])
            for name in ("blockMesh", "topoSet", "subsetMesh", "checkMesh", "createPatch", "postProcess", "compressibleInterFoam"):
                self.assertIn("command -v " + name, command[2])


class ProjectionTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        dst = patch.object(batch, "OUT_DIR", str(self.root))
        dst.start()
        self.addCleanup(dst.stop)
        self.candidate = next(c for c in batch.CANDIDATES if c["id"] == "G1")
        self.mesh = [(0., 0., 0.), (.01, 0., 0.), (0., .001, 0.)]
        (self.root / "0").mkdir()
        (self.root / "0/C").write_text("internalField nonuniform List<vector>\n2\n((0 0 0) (0.01 0 0));")
        for t, a in [("1.4", .7), ("2.8", 1.)]:
            frame = self.root / t
            frame.mkdir()
            for field, values in [("alpha.polymer", f"{a} 0"), ("T", "508.15 348.15"),
                                  ("p_rgh", "1200000 -5000"), ("muCrossWLF", "19 29")]:
                (frame / field).write_text(f"internalField nonuniform List<scalar> 2 ({values});")
            (frame / "rhoTait").write_text("internalField uniform 1085;")

    def read(self, n=2, lines=("[solidCrossWLFTait] sampled",), steps=7):
        return batch.analyze_solved_case(self.candidate, self.root, n, 1.3, lines, steps)

    def test_physical_units_fractional_fill_and_dry_vertex(self):
        result = self.read()
        self.assertAlmostEqual(result["arrival_t"][0], .7)
        self.assertIsNone(result["arrival_t"][1])
        summary = batch.summarize(result, self.mesh)
        self.assertEqual(summary["timeline"], [{"time_s": 1.4, "fill_pct": 35.},
                                              {"time_s": 2.8, "fill_pct": 50.}])
        self.assertEqual(summary["written_frames"], 2)
        self.assertEqual(summary["timesteps"], 7)
        self.assertEqual(summary["mu_crosswlf_mean_pa_s"], 19.)
        self.assertEqual(summary["rho_tait_mean_kg_m3"], 1085.)
        self.assertEqual(summary["raw_openfoam_peak_p_mpa"], 1.2)
        self.assertNotIn("peak_clamping_ton", summary)
        self.assertNotIn("cycle_time_s", summary)
        expected = struct.pack("<4sIIIffff", b"SMFD", 2, 3, 4, 2.8, 0., 235., 0.)
        for row in [(.25, 235., 1.2), (-1., 75., -.005), (.25, 235., 1.2)]:
            expected += struct.pack("<fff", *row)
        self.assertEqual(Path(summary["mfield_path"]).read_bytes(), expected)
        self.assertEqual(summary["mfield_size_bytes"], len(expected))
        self.assertEqual(summary["mfield_sha256"], hashlib.sha256(expected).hexdigest())
        with self.assertRaises(FileExistsError):
            batch.project_to_mfield(result, self.mesh)

    def test_reject_unmatched_samples(self):
        for mesh in [[], self.mesh[:2], self.mesh[:2] + [(0., 0., .021)]]:
            with self.subTest(mesh=mesh), self.assertRaises(ValueError):
                batch.project_to_mfield(self.read(), mesh)
        self.assertFalse(list(self.root.glob("*.mfield")))

    def test_reject_unproven_or_truncated_run(self):
        for args in [dict(n=3), dict(lines=[]), dict(lines=["other"]), dict(steps=1)]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                self.read(**args)
        (self.root / "2.8").rename(self.root / "2.7")
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.read()
        (self.root / "2.7").rename(self.root / "1.40")
        with self.assertRaises(ValueError):
            self.read()

    def test_reject_bad_cells_or_missing_fields(self):
        for field, content in [
            ("alpha.polymer", "uniform -1"), ("T", "uniform 0"), ("p_rgh", "uniform 1e999"),
            ("muCrossWLF", "nonuniform List<scalar> 2 (nan 1)"), ("rhoTait", "uniform 0"),
            ("T", "nonuniform List<scalar> 2 (70)"), ("p_rgh", "nonuniform List<scalar> 1 (5)"),
        ]:
            p = self.root / "1.4" / field
            original = p.read_text()
            p.write_text(f"internalField {content};")
            with self.subTest(field=field, content=content), self.assertRaises(ValueError):
                self.read()
            p.write_text(original)
        for field in ["muCrossWLF", "T", "0/C"]:
            p = self.root / "1.4" / field if "/" not in field else self.root / field
            original = p.read_text()
            p.unlink()
            with self.subTest(field=field), self.assertRaises(FileNotFoundError):
                self.read()
            p.write_text(original)


if __name__ == "__main__":
    unittest.main()
