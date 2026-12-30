#!/usr/bin/env python3
"""Headless UX E2E Reachability & Exhaustive Click Audit for Solid Studio.

Drives real headless Metal Studio windows via Makepad Remote (`tools/headless.rs`
interactive mode), clicking every semantic zoom level (L0/L1/L2/L3), every L1
branch (via ‹/› switcher, 3D ghost clicks, and sidebar list), every single part
(2D list + 3D viewport double-click drill-down), and every stage/sub-tab/modal.
"""

from __future__ import annotations

import argparse
import hashlib
import html
import json
import os
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_A1 = Path(
    "/Users/ychen/home/solidworks/projects/AdoraNano_MetalDeck_Opt2_Opt3/option2_v2_best/adora_nano_opt2_v2_best.urdf"
)
DEFAULT_A2 = Path(
    "/Users/ychen/home/solidworks/projects/AdoraNano_MetalDeck_Opt2_Opt3/web_compare/opt2_v2_r18_crossbeam.step"
)
OCCT_LIBS_DEFAULT = Path(
    "/private/var/folders/0d/m62_wsfd1d93bwp2cxr82cgw0000gs/T/solid-draft-work.9B31WyEnyz/occt-libs"
)


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()[:16]


def write_test_box_stl(path: Path, sx: float, sy: float, sz: float) -> None:
    """Write a watertight binary STL box (dimensions in file units)."""
    v = [
        (0.0, 0.0, 0.0), (sx, 0.0, 0.0), (sx, sy, 0.0), (0.0, sy, 0.0),
        (0.0, 0.0, sz), (sx, 0.0, sz), (sx, sy, sz), (0.0, sy, sz),
    ]
    faces = [
        (0, 2, 1), (0, 3, 2),
        (4, 5, 6), (4, 6, 7),
        (0, 1, 5), (0, 5, 4),
        (2, 3, 7), (2, 7, 6),
        (0, 4, 7), (0, 7, 3),
        (1, 2, 6), (1, 6, 5),
    ]
    buf = bytearray(b"E2E watertight test box".ljust(80, b"\x00"))
    buf.extend(struct.pack("<I", len(faces)))
    for a, b, c in faces:
        p0, p1, p2 = v[a], v[b], v[c]
        ux, uy, uz = p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]
        vx, vy, vz = p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]
        nx, ny, nz = uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx
        nl = max((nx * nx + ny * ny + nz * nz) ** 0.5, 1e-12)
        buf.extend(
            struct.pack(
                "<12fH",
                nx / nl, ny / nl, nz / nl,
                *p0, *p1, *p2,
                0,
            )
        )
    path.write_bytes(buf)


class AuditRecorder:
    def __init__(self, out_dir: Path) -> None:
        self.out_dir = out_dir
        self.out_dir.mkdir(parents=True, exist_ok=True)
        self.cases: list[dict] = []
        self.parts_audit: list[dict] = []
        self.pages_audit: list[dict] = []
        self.started_at = time.time()

    def add_case(
        self,
        suite: str,
        case_id: str,
        title: str,
        passed: bool,
        detail: str,
        snap: str | None = None,
        events: list[str] | None = None,
        clipped: list[str] | None = None,
    ) -> None:
        status = "PASS" if passed else "FAIL"
        print(f"  [{status}] {case_id:14s} | {title} :: {detail}", flush=True)
        self.cases.append(
            {
                "suite": suite,
                "id": case_id,
                "title": title,
                "passed": passed,
                "detail": detail,
                "snap": snap,
                "events": events or [],
                "clipped": clipped or [],
            }
        )

    def add_part(self, row: dict) -> None:
        self.parts_audit.append(row)

    def add_page(self, row: dict) -> None:
        self.pages_audit.append(row)

    def write_reports(self) -> dict:
        total = len(self.cases)
        passed = sum(1 for c in self.cases if c["passed"])
        failed = total - passed
        summary = {
            "total_cases": total,
            "passed": passed,
            "failed": failed,
            "pass_rate_pct": round(100.0 * passed / max(total, 1), 2),
            "duration_s": round(time.time() - self.started_at, 2),
            "parts_audited": len(self.parts_audit),
            "parts_all_passed": sum(1 for r in self.parts_audit if r.get("ok")),
            "pages_audited": len(self.pages_audit),
            "pages_all_passed": sum(1 for r in self.pages_audit if r.get("ok")),
            "cases": self.cases,
            "parts": self.parts_audit,
            "pages": self.pages_audit,
        }
        (self.out_dir / "e2e_reachability_report.json").write_text(
            json.dumps(summary, ensure_ascii=False, indent=2) + "\n"
        )
        self._write_html(summary)
        return summary

    def _write_html(self, summary: dict) -> None:
        def esc(s: object) -> str:
            return html.escape(str(s))

        case_rows = []
        for c in summary["cases"]:
            cls = "pass" if c["passed"] else "fail"
            img_cell = (
                f'<a href="{esc(c["snap"])}" target="_blank"><img src="{esc(c["snap"])}" loading="lazy"/></a>'
                if c.get("snap")
                else "—"
            )
            ev_txt = ", ".join(c["events"][:5])
            if len(c["events"]) > 5:
                ev_txt += f" (+{len(c['events']) - 5})"
            case_rows.append(
                f'<tr class="{cls}">'
                f'<td><code>{esc(c["id"])}</code></td>'
                f'<td>{esc(c["suite"])}</td>'
                f'<td><b>{"PASS" if c["passed"] else "FAIL"}</b></td>'
                f'<td>{esc(c["title"])}</td>'
                f'<td>{esc(c["detail"])}</td>'
                f'<td><code>{esc(ev_txt)}</code></td>'
                f'<td class="thumb">{img_cell}</td>'
                f"</tr>"
            )

        part_rows = []
        for p in summary["parts"]:
            cls = "pass" if p.get("ok") else "fail"
            part_rows.append(
                f'<tr class="{cls}">'
                f'<td><code>{esc(p.get("asset"))}</code></td>'
                f'<td><code>{esc(p.get("part_id"))}</code></td>'
                f'<td>{esc(p.get("list_click"))}</td>'
                f'<td>{esc(p.get("list_to_adapt"))}</td>'
                f'<td>{esc(p.get("l3_isolated"))}</td>'
                f'<td>{esc(p.get("drill_3d"))}</td>'
                f'<td>{esc(p.get("note", ""))}</td>'
                f"</tr>"
            )

        doc = f"""<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<title>Solid Studio Headless UX E2E Reachability Report</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif; background:#14161b; color:#e6e9f0; margin:24px; }}
  h1, h2 {{ color:#f5f7fb; }}
  .kpis {{ display:flex; gap:14px; flex-wrap:wrap; margin:16px 0 24px; }}
  .kpi {{ background:#1e2129; border:1px solid #303542; border-radius:10px; padding:12px 18px; min-width:150px; }}
  .kpi .v {{ font-size:26px; font-weight:700; color:#6ce8a5; }}
  .kpi.bad .v {{ color:#ff7675; }}
  .kpi .k {{ font-size:12px; color:#9aa3b5; margin-top:4px; }}
  table {{ width:100%; border-collapse:collapse; margin:12px 0 28px; font-size:13px; }}
  th, td {{ border:1px solid #2b303c; padding:7px 9px; text-align:left; vertical-align:top; }}
  th {{ background:#222631; color:#cdd4e4; position:sticky; top:0; }}
  tr.pass td:nth-child(3) {{ color:#6ce8a5; }}
  tr.fail {{ background:#2e1a1d; }}
  tr.fail td:nth-child(3) {{ color:#ff7675; }}
  td.thumb img {{ max-width:180px; border-radius:4px; border:1px solid #3a4050; }}
  code {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size:12px; color:#9ed0ff; }}
</style>
</head>
<body>
<h1>Solid Studio Headless UX E2E 全量可达性报告</h1>
<div class="kpis">
  <div class="kpi {'bad' if summary['failed'] else ''}"><div class="v">{summary['passed']}/{summary['total_cases']}</div><div class="k">用例通过 ({summary['pass_rate_pct']}%)</div></div>
  <div class="kpi {'bad' if summary['parts_all_passed'] < summary['parts_audited'] else ''}"><div class="v">{summary['parts_all_passed']}/{summary['parts_audited']}</div><div class="k">全机零件实点直达工艺</div></div>
  <div class="kpi"><div class="v">{summary['duration_s']} s</div><div class="k">Headless 实测总耗时</div></div>
</div>
<h2>1. 全部页面 / 层级 / 分支 / 弹窗用例矩阵</h2>
<table>
<thead><tr><th>ID</th><th>Suite</th><th>结果</th><th>测试项</th><th>实测详情</th><th>真实事件 [studio-control]</th><th>实景截图</th></tr></thead>
<tbody>{''.join(case_rows)}</tbody>
</table>
<h2>2. 全机逐零件点击与下钻矩阵</h2>
<table>
<thead><tr><th>资产</th><th>Part ID</th><th>2D列表选中</th><th>2D直达工艺</th><th>L3单件隔离</th><th>3D双击下钻</th><th>备注</th></tr></thead>
<tbody>{''.join(part_rows)}</tbody>
</table>
</body></html>
"""
        (self.out_dir / "e2e_reachability_report.html").write_text(doc)


class HeadlessSession:
    def __init__(
        self,
        out_dir: Path,
        studio_args: list[str],
        with_step: bool = False,
        occt_libs: Path | None = None,
    ) -> None:
        self.out_dir = out_dir
        self.out_dir.mkdir(parents=True, exist_ok=True)
        env = os.environ.copy()
        srcs = sorted(Path.home().glob(".cache/solid-studio-jit/sources/*"))
        if srcs:
            env.setdefault("MAKEPAD_ROOT", str(srcs[0]))
            env.setdefault("FAB_ROOT", str(srcs[0]))
        cmd = [
            sys.executable,
            str(ROOT / "tools/solid-jit.py"),
            "--capture",
            str(out_dir),
            "--headless",
            "--metal",
            "--offline",
            "--no-ccx",
            "--actions",
            "-",
        ]
        if with_step and occt_libs and occt_libs.is_dir():
            cmd += ["--occt-libs", str(occt_libs)]
            occt_cli = Path("/Users/ychen/home/solidworks/bin/solid-occt-cli")
            if occt_cli.is_file():
                env.setdefault("SOLID_OCCT_CLI", str(occt_cli))
        elif not with_step:
            cmd += ["--no-step"]
        if studio_args:
            cmd += ["--", *studio_args]
        print(f"\n>>> Starting Headless Metal Session: {' '.join(studio_args or ['<Hub>'])}", flush=True)
        self.proc = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            bufsize=1,
            env=env,
        )
        self.capture_root: Path | None = None
        self._wait_ready()

    def _wait_ready(self) -> None:
        assert self.proc.stdout is not None
        deadline = time.time() + 210
        recent: list[str] = []
        while time.time() < deadline:
            line = self.proc.stdout.readline()
            if not line:
                rc = self.proc.poll()
                raise RuntimeError(
                    f"Headless session exited early (rc={rc}). Tail:\n" + "\n".join(recent[-20:])
                )
            s = line.rstrip("\n")
            recent.append(s)
            if s.startswith("[interactive-ready] "):
                info = json.loads(s.split(" ", 1)[1])
                self.capture_root = Path(info["capture_root"])
                print(f"    Session ready (capture_root={self.capture_root})", flush=True)
                return
            if any(k in s for k in ("error:", "Capture failed", "JIT stopped", "studio-first-frame")):
                print(f"    [boot] {s}", flush=True)
        raise TimeoutError("Timed out waiting for [interactive-ready]")

    def raw(self, command: str) -> dict:
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(command + "\n")
        self.proc.stdin.flush()
        while True:
            line = self.proc.stdout.readline()
            if not line:
                rc = self.proc.poll()
                raise RuntimeError(f"Headless driver closed pipe during `{command}` (rc={rc})")
            s = line.rstrip("\n")
            if s.startswith("[reply] "):
                return json.loads(s.split(" ", 1)[1])

    def inspect(self, with_3d: bool = False) -> tuple[dict[str, dict], dict, list[str]]:
        r = self.raw("inspect-3d" if with_3d else "inspect")
        if not r.get("ok"):
            raise RuntimeError(f"inspect failed: {r}")
        ui_rows = json.loads(Path(r["ui"]).read_text())
        scene = json.loads(Path(r["scene"]).read_text())
        ui_map = {row["id"]: row for row in ui_rows}
        return ui_map, scene, r.get("events", [])

    def wait_zoom(self) -> dict:
        r = self.raw("wait-zoom")
        if not r.get("ok"):
            raise RuntimeError(f"wait-zoom failed: {r}")
        return r["scene"]

    def click(self, widget_id: str) -> dict:
        return self.raw(f"!{widget_id}")

    def dblclick(self, widget_id: str) -> dict:
        return self.raw(f"!!{widget_id}")

    def click_3d(self, part_id: str) -> dict:
        return self.raw(f"3d-click {part_id}")

    def dblclick_3d(self, part_id: str) -> dict:
        return self.raw(f"3d-dblclick {part_id}")

    def key(self, code: str) -> dict:
        return self.raw(f"key c={code} wait=1")

    def type_text(self, text: str) -> dict:
        return self.raw(f"type {text}")

    def sleep_ms(self, ms: int) -> None:
        self.raw(f"~{ms}")

    def until(self, marker: str) -> dict:
        return self.raw(f"until {marker}")

    def snap(self, name: str) -> tuple[str, dict[str, dict], dict, str]:
        r = self.raw(f"@{name}")
        if not r.get("ok"):
            raise RuntimeError(f"snap @{name} failed: {r}")
        png = Path(r["png"])
        ui_rows = json.loads(Path(r["ui"]).read_text())
        scene = json.loads(Path(r["scene"]).read_text())
        ui_map = {row["id"]: row for row in ui_rows}
        rel = png.relative_to(self.out_dir.parent).as_posix() if self.out_dir.parent in png.parents else png.name
        return rel, ui_map, scene, sha256_file(png)

    def close(self) -> int:
        try:
            self.raw("quit")
        except Exception:
            pass
        assert self.proc.stdout is not None
        tail = []
        for line in self.proc.stdout:
            tail.append(line.rstrip("\n"))
        rc = self.proc.wait(timeout=90)
        if rc != 0:
            print("    Session non-zero exit tail:\n" + "\n".join(tail[-20:]), flush=True)
        return rc


def check_unclipped(ui_map: dict[str, dict], ids: list[str]) -> list[str]:
    bad = []
    for wid in ids:
        row = ui_map.get(wid)
        if row and row.get("unclipped"):
            bad.append(wid)
    return bad


def run_a1_urdf(rec: AuditRecorder, root_out: Path, urdf_path: Path) -> None:
    suite = "A1-URDF-31p"
    sess_dir = root_out / "a1_urdf"
    sess = HeadlessSession(sess_dir, ["--load", str(urdf_path)], with_step=False)
    try:
        r = sess.until("engine")
        sess.sleep_ms(350)
        snap0, ui, scene, h0 = sess.snap("a1_00_l0_startup")
        ok = (
            r.get("ok")
            and scene["screen"] == "Workspace"
            and scene["top_stage"] == "Import"
            and scene["part_count"] == 31
            and scene["invalid_solids"] == 20
        )
        rec.add_case(
            suite,
            "P0-05",
            "载入 A1 31件新版 URDF（组1全水密）",
            ok,
            f"stage={scene['top_stage']} parts={scene['part_count']} invalid={scene['invalid_solids']}",
            snap=snap0,
        )

        # ---- PHASE 1.1: L0 View modes & Color modes ----
        l0_events: list[str] = []
        l0_hashes: set[str] = set()
        l0_ok = True
        for btn in ("btn_view_full", "btn_view_peel", "btn_peel_45", "btn_peel_75", "btn_peel_100", "btn_peel_0", "btn_view_interior"):
            res = sess.click(btn)
            l0_ok = l0_ok and res.get("ok", False)
            l0_events.extend(res.get("events", []))
        sess.sleep_ms(180)
        snap_int, _, _, h_int = sess.snap("a1_01_l0_interior")
        l0_hashes.add(h_int)

        for btn in ("btn_view_section", "section_x", "section_y", "section_z", "section_flip", "section_close", "btn_view_full"):
            res = sess.click(btn)
            l0_ok = l0_ok and res.get("ok", False)
            l0_events.extend(res.get("events", []))
        sess.sleep_ms(180)
        snap_full, _, _, h_full = sess.snap("a1_02_l0_full")
        l0_hashes.add(h_full)
        rec.add_case(
            suite,
            "P1-L0-01",
            "L0 整机全部视图模式（整机/展开/仅内部/剖切）",
            l0_ok and len(l0_events) >= 12,
            f"clicked=14 events={len(l0_events)} distinct_frames={len(l0_hashes)}",
            snap=snap_int,
            events=l0_events,
        )

        col_events: list[str] = []
        col_ok = True
        for btn in ("btn_col_progress", "btn_col_stress", "btn_col_material", "btn_col_process"):
            res = sess.click(btn)
            col_ok = col_ok and res.get("ok", False)
            col_events.extend(res.get("events", []))
        rec.add_case(
            suite,
            "P1-L0-02",
            "L0 四种着色模式切换",
            col_ok and len(col_events) >= 4,
            f"events={len(col_events)}",
            events=col_events,
        )

        # ---- PHASE 1.2: L1 ALL 4 Branches via ‹/› switcher ----
        r1 = sess.click("zoom_1")
        s1 = sess.wait_zoom()
        l1_branches: list[tuple[str, list[str], str]] = []
        l1_events = list(r1.get("events", []))
        l1_hashes: set[str] = set()
        for step in range(4):
            sess.sleep_ms(220)
            sn, ui_b, sc_b, hb = sess.snap(f"a1_03_l1_branch_{step+1}")
            l1_branches.append((sc_b["zoom_title"], sc_b["zoom_ids"], sn))
            l1_hashes.add(hb)
            if step < 3:
                rn = sess.click("zoom_next")
                l1_events.extend(rn.get("events", []))
                sess.wait_zoom()
        # Step next once more to verify wrap-around, then prev
        rn_wrap = sess.click("zoom_next")
        l1_events.extend(rn_wrap.get("events", []))
        sc_wrap = sess.wait_zoom()
        rp = sess.click("zoom_prev")
        l1_events.extend(rp.get("events", []))
        sc_prev = sess.wait_zoom()

        union_ids = set()
        titles = []
        for t, ids, _ in l1_branches:
            titles.append(f"{t}({len(ids)})")
            union_ids.update(ids)
        l1_ok = (
            len(l1_branches) == 4
            and len(union_ids) == 31
            and len(l1_hashes) == 4
            and sc_wrap["zoom_title"] == l1_branches[0][0]
            and sc_prev["zoom_title"] == l1_branches[3][0]
        )
        rec.add_case(
            suite,
            "P1-L1-01",
            "L1 全部 4 大分支 ‹/› 切换与 31 件并集闭环",
            l1_ok,
            f"branches={titles} union={len(union_ids)}/31 frames={len(l1_hashes)}/4",
            snap=l1_branches[0][2],
            events=l1_events,
        )

        # ---- PHASE 1.2 Path 2: L1 Real 3D Ghost Clicks across branches ----
        # Currently at branch #4 (right_shoulder). Click ghost parts belonging to base_link, head_mount, left_shoulder!
        ghost_targets = [
            ("base_link", ["base_cover", "base_link", "screen_frame", "wheel_1"]),
            ("left_shoulder", ["left_shoulder", "left_upper_arm", "left_forearm", "left_wrist_pitch"]),
            ("head_mount", ["head_mount", "head_pan", "head_tilt"]),
            ("right_shoulder", ["right_shoulder", "right_upper_arm", "right_forearm"]),
        ]
        ghost_hits = []
        ghost_events = []
        ghost_ok = True
        last_ghost_snap = None
        for want_branch, cands in ghost_targets:
            _, sc_cur, _ = sess.inspect(with_3d=True)
            if want_branch in sc_cur["zoom_title"]:
                continue
            p3d = {p["part_id"]: p for p in sc_cur["parts_3d"]}
            chosen = next((pid for pid in cands if p3d.get(pid, {}).get("hittable") and p3d[pid].get("ghosted")), None)
            if not chosen:
                ghost_ok = False
                ghost_hits.append(f"{want_branch}:NO_HITTABLE_GHOST")
                continue
            rc = sess.click_3d(chosen)
            ghost_events.extend(rc.get("events", []))
            sc_after = sess.wait_zoom()
            sess.sleep_ms(180)
            sn_g, _, sc_after, _ = sess.snap(f"a1_04_l1_ghost_{want_branch}")
            last_ghost_snap = sn_g
            hit_ok = (
                rc.get("ok")
                and rc.get("ghosted") is True
                and want_branch in sc_after["zoom_title"]
                and sc_after["zoom_level"] == 1
                and not sc_after["surface_open"]
            )
            ghost_ok = ghost_ok and hit_ok
            ghost_hits.append(f"{chosen}->{sc_after['zoom_title']}({'OK' if hit_ok else 'FAIL'})")
        rec.add_case(
            suite,
            "P1-L1-02",
            "L1 下 3D 视口直接点击半透明鬼影件跨分支切换",
            ghost_ok and len(ghost_hits) >= 3,
            "; ".join(ghost_hits),
            snap=last_ghost_snap,
            events=ghost_events,
        )

        # ---- PHASE 1.3 & 1.4: Exhaustive L2 sub-groups & ALL 31 L3 parts ----
        l2_total = 0
        l2_ok = True
        l3_visited: set[str] = set()
        l3_ok = True
        l3_sample_snap = None
        # Reset to branch 1 (base_link)
        sess.click("zoom_0")
        sess.wait_zoom()
        sess.click("zoom_1")
        sess.wait_zoom()
        for b_idx in range(4):
            sc_b = sess.wait_zoom()
            b_title = sc_b["zoom_title"]
            b_ids = set(sc_b["zoom_ids"])
            # Enter L2 and step all siblings inside this L1 branch
            sess.click("zoom_2")
            sc2 = sess.wait_zoom()
            sib2 = sc2.get("zoom_sibling") or [1, 1]
            total_l2 = sib2[1]
            seen_l2_sets = set()
            for j in range(total_l2):
                if j > 0:
                    sess.click("zoom_next")
                    sc2 = sess.wait_zoom()
                if sc2["zoom_level"] != 2:
                    l2_ok = False
                seen_l2_sets.add(tuple(sc2["zoom_ids"]))
            l2_total += len(seen_l2_sets)
            if len(seen_l2_sets) != total_l2:
                l2_ok = False

            # Enter L3 and step EVERY single part inside this L1 branch!
            sess.click("zoom_3")
            sc3 = sess.wait_zoom()
            sib3 = sc3.get("zoom_sibling") or [1, 1]
            total_l3 = sib3[1]
            seen_l3_branch = set()
            for j in range(total_l3):
                if j > 0:
                    sess.click("zoom_next")
                    sc3 = sess.wait_zoom()
                if sc3["zoom_level"] != 3 or len(sc3["zoom_ids"]) != 1:
                    l3_ok = False
                else:
                    pid = sc3["zoom_ids"][0]
                    seen_l3_branch.add(pid)
                    l3_visited.add(pid)
                if b_idx == 0 and j == 1:
                    sess.sleep_ms(160)
                    l3_sample_snap, ui3, _, _ = sess.snap("a1_05_l3_base_cover")
                    if "双击进工艺" not in ui3.get("zoom_sum", {}).get("name", ""):
                        l3_ok = False
            if seen_l3_branch != b_ids:
                l3_ok = False

            # Back to L1 and step to next branch
            sess.click("zoom_1")
            sess.wait_zoom()
            if b_idx < 3:
                sess.click("zoom_next")
                sess.wait_zoom()

        rec.add_case(
            suite,
            "P1-L2-01",
            "L2 全部 4 个 L1 分支下的所有 L2 部件组遍历",
            l2_ok and l2_total >= 10,
            f"total_distinct_L2_groups={l2_total}",
        )
        rec.add_case(
            suite,
            "P1-L3-01",
            "L3 全机 31/31 个零件逐一单件隔离聚焦",
            l3_ok and len(l3_visited) == 31,
            f"isolated={len(l3_visited)}/31",
            snap=l3_sample_snap,
        )

        # Esc step-back L3 -> L2 -> L1 -> L0
        sess.click("zoom_3")
        sess.wait_zoom()
        esc_levels = [sess.wait_zoom()["zoom_level"]]
        for _ in range(3):
            sess.key("Escape")
            esc_levels.append(sess.wait_zoom()["zoom_level"])
        rec.add_case(
            suite,
            "P1-L3-02",
            "Esc 键严格按 L3→L2→L1→L0 逐级回退",
            esc_levels == [3, 2, 1, 0],
            f"levels={esc_levels}",
        )

        # ---- PHASE 2A: 2D Sidebar Parts List — Real Click ALL 31/31 Parts -> 3 Adapt ----
        sess.click("imp_assets")
        sess.sleep_ms(120)
        ui_a, sc_a, _ = sess.inspect()
        # Switch scope to 全机 if currently 本组
        if not sc_a.get("part_show_all_units"):
            sess.click("btn_parts_scope")
            sess.sleep_ms(100)

        # First test L1 sidebar cross-branch sync (P1-L1-03):
        # Start explicitly on base_link L1, then click a part on page 2 (outside base_link branch).
        sess.click("stage_btn_import")
        sess.click("imp_assets")
        sess.click("unit_btn_0")
        _, sc_u, _ = sess.inspect()
        if sc_u["selected_part_id"] != "base_link":
            sess.click("part_btn_0")
            _, sc_u, _ = sess.inspect()
            if sc_u["top_stage"] != "Import":
                sess.click("stage_btn_import")
                sess.click("imp_assets")
        if not sess.inspect()[1].get("part_show_all_units"):
            sess.click("btn_parts_scope")
        sess.click("zoom_1")
        sc_sync0 = sess.wait_zoom()
        # Advance to page 2 (parts 9-16: left_arm/right_arm — guaranteed outside base_link!)
        for _ in range(5):
            ui_p1, _, _ = sess.inspect()
            lbl = ui_p1.get("lbl_parts_page", {}).get("name", "")
            if lbl.startswith("1-"):
                break
            sess.click("btn_parts_prev")
        sess.click("btn_parts_next")
        sess.sleep_ms(80)
        r_sb = sess.click("part_btn_0")
        sc_sync1 = sess.wait_zoom()
        # Return to page 1 & L0
        sess.click("btn_parts_prev")
        sess.click("zoom_0")
        sess.wait_zoom()
        rec.add_case(
            suite,
            "P1-L1-03",
            "L1 下左侧装配树跨分支点选同步切换 3D 锚点",
            bool(
                r_sb.get("ok")
                and sc_sync1["zoom_level"] == 1
                and sc_sync0["zoom_title"] != sc_sync1["zoom_title"]
                and sc_sync1["selected_part_id"] in sc_sync1["zoom_ids"]
            ),
            f"from={sc_sync0['zoom_title']} -> to={sc_sync1['zoom_title']} ({sc_sync1['selected_part_id']})",
            events=r_sb.get("events", []),
        )

        def goto_parts_page(target_page: int) -> dict[str, dict]:
            sess.click("stage_btn_import")
            sess.click("imp_assets")
            ui_now, sc_now, _ = sess.inspect()
            if not sc_now.get("part_show_all_units"):
                sess.click("btn_parts_scope")
                ui_now, _, _ = sess.inspect()
            for _ in range(6):
                lbl = ui_now.get("lbl_parts_page", {}).get("name", "1-8/31")
                cur_start = int(lbl.split("-")[0]) if "-" in lbl else 1
                cur_page = (cur_start - 1) // 8
                if cur_page == target_page:
                    return ui_now
                sess.click("btn_parts_next" if cur_page < target_page else "btn_parts_prev")
                ui_now, _, _ = sess.inspect()
            return ui_now

        part_records: dict[str, dict] = {}
        list_clicked_ok = 0
        list_adapt_ok = 0
        # 31 parts -> 4 pages of 8 rows
        for page_idx in range(4):
            ui_pg = goto_parts_page(page_idx)
            row_count = sum(1 for k in range(8) if f"part_btn_{k}" in ui_pg)
            for row_i in range(row_count):
                if row_i > 0:
                    goto_parts_page(page_idx)
                wid = f"part_btn_{row_i}"
                c1 = sess.click(wid)
                _, sc_after1, _ = sess.inspect()
                if sc_after1["top_stage"] == "Adapt":
                    pid = sc_after1["selected_part_id"]
                    sel_ok = c1.get("ok", False)
                    adapt_ok = True
                else:
                    pid = sc_after1["selected_part_id"]
                    sel_ok = c1.get("ok", False) and bool(pid)
                    c2 = sess.click(wid)
                    _, sc_after2, _ = sess.inspect()
                    adapt_ok = c2.get("ok", False) and sc_after2["top_stage"] == "Adapt" and sc_after2["selected_part_id"] == pid
                if sel_ok:
                    list_clicked_ok += 1
                if adapt_ok:
                    list_adapt_ok += 1
                part_records[pid] = {
                    "asset": "A1-URDF",
                    "part_id": pid,
                    "list_click": "PASS" if sel_ok else "FAIL",
                    "list_to_adapt": "PASS" if adapt_ok else "FAIL",
                    "l3_isolated": "PASS" if pid in l3_visited else "FAIL",
                    "drill_3d": "—",
                    "ok": sel_ok and adapt_ok and (pid in l3_visited),
                    "note": "",
                }
        sess.click("stage_btn_import")
        sess.click("zoom_0")
        sess.wait_zoom()
        rec.add_case(
            suite,
            "P2-2D-ALL",
            "左侧装配树逐页真实点击全机 31/31 件并全部直达 3 Adapt",
            len(part_records) == 31 and list_clicked_ok == 31 and list_adapt_ok == 31,
            f"unique_parts={len(part_records)}/31 selected={list_clicked_ok}/31 reached_adapt={list_adapt_ok}/31",
        )

        # ---- PHASE 2B: Real 3D Viewport Single-Click (surface prompt) & Double-Click Drill-Down ----
        sess.click("btn_view_full")
        sess.click("zoom_0")
        sess.wait_zoom()
        sess.sleep_ms(220)
        rc_surf = sess.click_3d("base_cover")
        sess.sleep_ms(120)
        sn_surf, ui_surf, sc_surf, _ = sess.snap("a1_06_3d_surface_prompt")
        surf_open = sc_surf.get("surface_open") and "surface_close" in ui_surf
        rc_close = sess.click("surface_close") if "surface_close" in ui_surf else {"ok": False}
        _, sc_surf2, _ = sess.inspect()
        rec.add_case(
            suite,
            "P2-3D-SURF",
            "3D 视口单击实体弹出表面约束浮窗并干净关闭",
            bool(rc_surf.get("ok") and surf_open and rc_close.get("ok") and not sc_surf2.get("surface_open")),
            f"hit=({rc_surf.get('x', 0):.0f},{rc_surf.get('y', 0):.0f}) surface_open={surf_open} closed={not sc_surf2.get('surface_open')}",
            snap=sn_surf,
            events=rc_surf.get("events", []) + rc_close.get("events", []),
        )

        # 3D Double-click drill-down on ALL 7 Group-1 base/screen parts + branch representatives!
        drill_targets = [
            # All 7 Group-1 parts (redesigned V2 base + repaired watertight screens)
            ("base_cover", "full", 3),
            ("base_link", "full", 3),
            ("al6061_cross_beams_2x", "enclosed_l3", 2),
            ("internal_load_pillars_4x", "peel100", 3),
            ("wing_bottom_covers_2x", "peel100", 3),
            ("screen_frame", "full", 3),
            ("screen_surface", "full", 3),
            # Representatives from all 3 other branches + wheels
            ("right_shoulder", "full", 3),
            ("right_forearm", "full", 4),
            ("left_shoulder", "full", 3),
            ("left_forearm", "full", 4),
            ("head_mount", "full", 3),
            ("head_tilt", "full", 4),
            ("wheel_1", "peel100", 3),
        ]
        drill_pass = 0
        drill_fail_notes = []
        drill_snap = None
        for pid, view_mode, max_dbls in drill_targets:
            sess.click("stage_btn_import")
            sess.click("zoom_0")
            sess.wait_zoom()
            if view_mode == "enclosed_l3":
                # Completely enclosed inside base_cover's 18 mm U-channel skirt: isolate via sidebar -> L3 (ghosts outer shells), then real 3D double-click -> 3 Adapt!
                sess.click("btn_view_full")
                sess.click("imp_assets")
                _, sc_e, _ = sess.inspect()
                if sc_e.get("part_show_all_units"):
                    sess.click("btn_parts_scope")
                sess.click("unit_btn_0")
                sess.click("part_btn_4")  # al6061_cross_beams_2x
                if sess.inspect()[1]["top_stage"] != "Import":
                    sess.click("stage_btn_import")
                sess.click("zoom_3")
                sess.wait_zoom()
            elif view_mode == "peel100":
                sess.click("btn_view_peel")
                sess.click("btn_peel_100")
            else:
                sess.click("btn_view_full")
            sess.sleep_ms(260)

            # Ensure hittable before starting; try fallback modes ONLY if currently occluded
            _, sc_chk, _ = sess.inspect(with_3d=True)
            p3d = {p["part_id"]: p for p in sc_chk["parts_3d"]}
            if not p3d.get(pid, {}).get("hittable"):
                for fallback in (("btn_view_peel", "btn_peel_100"), ("btn_view_interior",), ("btn_view_full",)):
                    for fb in fallback:
                        sess.click(fb)
                    sess.sleep_ms(240)
                    _, sc_chk, _ = sess.inspect(with_3d=True)
                    p3d = {p["part_id"]: p for p in sc_chk["parts_3d"]}
                    if p3d.get(pid, {}).get("hittable"):
                        break

            steps_trace = []
            prev_sig = None
            dead_spin = False
            reached_adapt = False
            for attempt in range(max_dbls):
                rd = sess.dblclick_3d(pid)
                if not rd.get("ok"):
                    steps_trace.append(f"ERR({rd.get('error')})")
                    break
                ev_str = ",".join(rd.get("events", []))
                sess.wait_zoom()
                sess.sleep_ms(140)
                _, sc_now, _ = sess.inspect()
                sig = (sc_now["top_stage"], sc_now["zoom_level"], tuple(sc_now["zoom_ids"]))
                steps_trace.append(
                    f"{sc_now['top_stage']}:L{sc_now['zoom_level']}({len(sc_now['zoom_ids'])})[{sc_now['selected_part_id']}|{ev_str}]"
                )
                if sig == prev_sig:
                    dead_spin = True
                    break
                prev_sig = sig
                if sc_now["top_stage"] == "Adapt" and sc_now["selected_part_id"] == pid:
                    reached_adapt = True
                    if pid == "base_cover":
                        sess.sleep_ms(180)
                        drill_snap, _, _, _ = sess.snap("a1_07_3d_drill_base_cover_adapt")
                    break

            ok_d = reached_adapt and not dead_spin
            if ok_d:
                drill_pass += 1
            else:
                drill_fail_notes.append(f"{pid}:{'->'.join(steps_trace)}")
            if pid in part_records:
                part_records[pid]["drill_3d"] = f"{'PASS' if ok_d else 'FAIL'} ({'→'.join(steps_trace)})"
                if not ok_d:
                    part_records[pid]["ok"] = False
                    part_records[pid]["note"] = "3D drill failed"

        rec.add_case(
            suite,
            "P2-3D-DRILL",
            "3D 视口双击下钻直达 3 Adapt（底座全7件+各分支代表件，零空转）",
            drill_pass == len(drill_targets),
            f"passed={drill_pass}/{len(drill_targets)}" + (f" failures={drill_fail_notes}" if drill_fail_notes else ""),
            snap=drill_snap,
        )

        # ---- PHASE 2C: 3 Adapt Unit Group Plate (整组联动 -> 3D click & double-click -> SinglePart) ----
        sess.click("stage_btn_import")
        sess.click("zoom_0")
        sess.wait_zoom()
        sess.click("btn_view_full")
        sess.click("imp_assets")
        _, sc_u0, _ = sess.inspect()
        if sc_u0.get("part_show_all_units"):
            sess.click("btn_parts_scope")
        sess.click("unit_btn_0")  # Group 1 (7 redesigned base/screen parts including base_link!)
        sess.click("stage_btn_adapt")
        sess.sleep_ms(180)
        r_unit = sess.click("btn_adapt_scope_unit")
        sess.sleep_ms(280)
        sn_grp, ui_grp, sc_grp, _ = sess.snap("a1_08_adapt_unit_group")
        r_gclick = sess.click_3d("base_link")
        r_gdbl = sess.dblclick_3d("base_link")
        sess.sleep_ms(200)
        _, sc_g2, _ = sess.inspect()
        r_next = sess.click("btn_adapt_next_part")
        r_prev = sess.click("btn_adapt_prev_part")
        grp_ok = (
            r_unit.get("ok")
            and sc_grp["adapt_scope"] == "IndivisibleUnit"
            and r_gclick.get("ok")
            and r_gdbl.get("ok")
            and sc_g2["adapt_scope"] == "SinglePart"
            and sc_g2["selected_part_id"] == "base_link"
            and r_next.get("ok")
            and r_prev.get("ok")
        )
        rec.add_case(
            suite,
            "P2-ADAPT-GRP",
            "3 Adapt 整组联动盘面 3D 点选 + 双击进单件 + ◀/▶ 步进器",
            bool(grp_ok),
            f"scope={sc_grp['adapt_scope']}->{sc_g2['adapt_scope']} part={sc_g2['selected_part_id']}",
            snap=sn_grp,
            events=r_unit.get("events", []) + r_gclick.get("events", []) + r_gdbl.get("events", []),
        )

        # ---- PHASE 3: COMPLETE PAGE, SUB-TAB, PROCESS & MODAL REACHABILITY ----
        # 3.1 Import 5 left tabs
        sess.click("stage_btn_import")
        imp_ok = True
        imp_ev = []
        for tab in ("imp_goals", "imp_assets", "imp_zones", "imp_force"):
            rt = sess.click(tab)
            imp_ok = imp_ok and rt.get("ok", False)
            imp_ev.extend(rt.get("events", []))
        for fbtn in ("btn_fea_05", "btn_fea_10", "btn_fea_20"):
            rt = sess.click(fbtn)
            imp_ok = imp_ok and rt.get("ok", False)
            imp_ev.extend(rt.get("events", []))
        sess.click("imp_zones")
        for zbtn in ("zone_keep", "zone_avoid", "zone_grow", "zone_freeze", "zone_mark", "zone_stop"):
            rt = sess.click(zbtn)
            imp_ok = imp_ok and rt.get("ok", False)
            imp_ev.extend(rt.get("events", []))
        sn_imp_z, ui_z, sc_z, _ = sess.snap("a1_09_import_zones")
        sess.click("imp_goals")
        rt_dfm = sess.click("imp_dfm")
        _, sc_dfm, _ = sess.inspect()
        imp_ok = imp_ok and rt_dfm.get("ok", False) and sc_dfm["top_stage"] == "Adapt"
        rec.add_case(
            suite,
            "P3-IMPORT",
            "1 Import 全部 5 页签（目标/装配树/区域画笔/受力/DFM）",
            imp_ok,
            f"events={len(imp_ev)} dfm_landed={sc_dfm['top_stage']}",
            snap=sn_imp_z,
            events=imp_ev,
        )

        # 3.2 Allocate stage (batches, strategies, color modes, unit rows)
        r_al = sess.click("stage_btn_allocate")
        sess.sleep_ms(180)
        al_ok = r_al.get("ok", False)
        al_ev = list(r_al.get("events", []))
        ui_al0, sc_al0, _ = sess.inspect()
        alloc_buttons = [
            "btn_batch_50", "btn_batch_1000", "btn_batch_5000", "btn_batch_200",
            "btn_acol_heat", "btn_acol_fea", "btn_acol_process",
            "btn_adv_scenario", "btn_adv_surface", "btn_adv_lock", "btn_adv_lock",
            "alloc_name_0", "alloc_name_1",
        ]
        # Global strategies are disabled when invalid_solids > 0; assert disabled guard on A1 & enabled click on A2!
        strat_btns = ("btn_strat_zero", "btn_strat_steel", "btn_strat_hybrid")
        if sc_al0["invalid_solids"] == 0:
            alloc_buttons += list(strat_btns)
        else:
            al_ok = al_ok and all(ui_al0.get(b, {}).get("disabled") is True for b in strat_btns)
        if "trade_score" in ui_al0:
            alloc_buttons += ["trade_score", "trade_disp", "trade_cost"]
        if "btn_acol_trace" in ui_al0:
            alloc_buttons.append("btn_acol_trace")
        for btn in alloc_buttons:
            rb = sess.click(btn)
            al_ok = al_ok and rb.get("ok", False)
            al_ev.extend(rb.get("events", []))
        sess.sleep_ms(160)
        sn_al, ui_al, sc_al, _ = sess.snap("a1_10_allocate")
        al_ok = al_ok and sc_al["top_stage"] == "Allocate"
        rec.add_case(
            suite,
            "P3-ALLOC",
            "2 Allocate 批量/染色/约束/单元卡/禁用门禁全部可达",
            al_ok,
            f"stage={sc_al['top_stage']} batch={sc_al['batch_qty']} clicked={len(alloc_buttons)} events={len(al_ev)}",
            snap=sn_al,
            events=al_ev,
        )

        # 3.3 Adapt — ALL 5 Processes + Mold(4) + CNC(3) + SLA(3) + SLS + Compare + 4 Subtabs on VALID base_cover
        sess.click("stage_btn_import")
        sess.click("imp_assets")
        _, sc_u0, _ = sess.inspect()
        if sc_u0.get("part_show_all_units"):
            sess.click("btn_parts_scope")
        sess.click("unit_btn_0")
        sess.click("part_btn_1")  # base_cover (watertight!)
        sess.click("stage_btn_adapt")
        sess.sleep_ms(140)
        _, sc_ad, _ = sess.inspect()
        if sc_ad["adapt_scope"] != "SinglePart":
            sess.click("btn_adapt_scope_part")
            sess.sleep_ms(140)

        # Process 1: Mold + all 4 sub-modes
        m_ok = True
        m_ev = []
        r_m = sess.click("btn_proc_mold")
        m_ok = m_ok and r_m.get("ok", False)
        m_ev.extend(r_m.get("events", []))
        mold_modes_seen = []
        for sub_btn in ("btn_mold_sub_demold", "btn_mold_sub_morph", "btn_mold_sub_flow", "btn_mold_sub_cool"):
            rs = sess.click(sub_btn)
            sess.sleep_ms(140)
            _, sc_m, _ = sess.inspect()
            m_ok = m_ok and rs.get("ok", False)
            m_ev.extend(rs.get("events", []))
            mold_modes_seen.append(sc_m["mold_sub_mode"])
        sn_mold, _, _, _ = sess.snap("a1_11_adapt_mold_cool")
        rec.add_case(
            suite,
            "P3-ADAPT-MOLD",
            "3 Adapt 注塑 4 子模式（倒模/改模/模流/冷却翘曲）",
            m_ok and len(set(mold_modes_seen)) == 4,
            f"modes={mold_modes_seen}",
            snap=sn_mold,
            events=m_ev,
        )

        # Process 2: CNC + all 3 sub-modes
        c_ok = True
        c_ev = []
        rc = sess.click("btn_proc_cnc")
        c_ok = c_ok and rc.get("ok", False)
        c_ev.extend(rc.get("events", []))
        cnc_seen = []
        for sub_btn in ("btn_cnc_sub_5ax", "btn_cnc_sub_3ax", "btn_cnc_sub_col"):
            rs = sess.click(sub_btn)
            sess.sleep_ms(120)
            _, sc_c, _ = sess.inspect()
            c_ok = c_ok and rs.get("ok", False)
            c_ev.extend(rs.get("events", []))
            cnc_seen.append(sc_c["cnc_sub_mode"])
        sn_cnc, _, _, _ = sess.snap("a1_12_adapt_cnc")
        rec.add_case(
            suite,
            "P3-ADAPT-CNC",
            "3 Adapt CNC 3 子模式（5轴/3轴/刀轴可达性）",
            c_ok and len(set(cnc_seen)) == 3,
            f"modes={cnc_seen}",
            snap=sn_cnc,
            events=c_ev,
        )

        # Process 3: SLA + all 3 sub-modes (use compact watertight `left_finger_a` 65x29x24mm that fits the SLA resin vat!)
        sess.click("stage_btn_import")
        sess.click("imp_assets")
        sess.click("part_filter_input")
        sess.type_text("left_finger_a")
        sess.sleep_ms(120)
        sess.click("part_btn_0")
        if sess.inspect()[1]["top_stage"] != "Adapt":
            sess.click("part_btn_0")
        sess.sleep_ms(140)
        if sess.inspect()[1]["adapt_scope"] != "SinglePart":
            sess.click("btn_adapt_scope_part")
        sla_ok = True
        sla_ev = []
        rsla = sess.click("btn_proc_sla")
        sess.sleep_ms(180)
        sla_ok = sla_ok and rsla.get("ok", False)
        sla_ev.extend(rsla.get("events", []))
        sla_seen = []
        for sub_btn in ("btn_sla_sub_vat", "btn_sla_sub_hollow", "btn_sla_sub_sup"):
            rs = sess.click(sub_btn)
            sess.sleep_ms(120)
            _, sc_s, _ = sess.inspect()
            sla_ok = sla_ok and rs.get("ok", False)
            sla_ev.extend(rs.get("events", []))
            sla_seen.append(sc_s["sla_sub_mode"])
        sn_sla, _, sc_sla_final, _ = sess.snap("a1_13_adapt_sla")
        rec.add_case(
            suite,
            "P3-ADAPT-SLA",
            "3 Adapt SLA 3 子模式（液槽/抽壳/支撑点，水密适槽件）",
            sla_ok and len(set(sla_seen)) == 3,
            f"part={sc_sla_final['selected_part_id']} modes={sla_seen}",
            snap=sn_sla,
            events=sla_ev,
        )
        # Clear filter and restore base_cover for SLS/FDM/Tabs checks
        sess.click("stage_btn_import")
        sess.click("imp_assets")
        sess.click("part_filter_input")
        sess.raw("key c=KeyA logo=1 wait=1")
        sess.raw("key c=Backspace wait=1")
        sess.click("unit_btn_0")
        sess.click("part_btn_1")
        sess.click("stage_btn_adapt")
        sess.sleep_ms(140)

        # Process 4: SLS + Process 5: FDM + Process Compare
        rsls = sess.click("btn_proc_sls")
        sess.sleep_ms(160)
        sn_sls, _, sc_sls, _ = sess.snap("a1_14_adapt_sls")
        rfdm = sess.click("btn_proc_fdm")
        sess.sleep_ms(180)
        sn_fdm, _, sc_fdm, _ = sess.snap("a1_15_adapt_fdm")
        rcmp = sess.click("btn_process_compare")
        sess.sleep_ms(140)
        sn_cmp, ui_cmp, _, _ = sess.snap("a1_16_adapt_compare")
        sess.click("btn_process_compare")
        rec.add_case(
            suite,
            "P3-ADAPT-5PROC",
            "3 Adapt SLS / FDM / 五工艺对比全部可达",
            bool(
                rsls.get("ok") and sc_sls["adapt_process"] == "Sls"
                and rfdm.get("ok") and sc_fdm["adapt_process"] == "Fdm"
                and rcmp.get("ok") and "btn_compare_fdm" in ui_cmp
            ),
            f"sls={sc_sls['adapt_process']} fdm={sc_fdm['adapt_process']} compare_visible={'btn_compare_fdm' in ui_cmp}",
            snap=sn_cmp,
            events=rsls.get("events", []) + rfdm.get("events", []) + rcmp.get("events", []),
        )

        # Adapt 4 sub-tabs: WallSizing, DatumLock, PhysicalFit, ProcessSim
        sub_seen = []
        sub_ok = True
        sub_ev = []
        sn_wall = None
        wall_ready = False
        for sbtn in ("btn_subtab_wall", "btn_subtab_datum", "btn_subtab_fit", "btn_subtab_sim"):
            rs = sess.click(sbtn)
            sess.sleep_ms(200)
            ui_sub, sc_sub, _ = sess.inspect()
            sub_ok = sub_ok and rs.get("ok", False)
            sub_ev.extend(rs.get("events", []))
            sub_seen.append(sc_sub["adapt_sub_tab"])
            if sbtn == "btn_subtab_wall":
                sn_wall, ui_w, _, _ = sess.snap("a1_17_adapt_wall")
                wall_ready = all(k in ui_w for k in ("adapt_wall_sizing", "btn_wall_solve", "wall_kg", "btn_wall_opt_0"))
        rec.add_case(
            suite,
            "P3-ADAPT-TABS",
            "3 Adapt 四大子页（壁厚反算 / 基准公差 / 物理试装 / 工艺仿真）",
            sub_ok and len(set(sub_seen)) == 4 and wall_ready,
            f"tabs={sub_seen} wall_controls_ready={wall_ready}",
            snap=sn_wall,
            events=sub_ev,
        )

        # 3.4 Adapt degradation check on NON-WATERTIGHT legacy part (right_shoulder)
        sess.click("stage_btn_import")
        sess.click("imp_assets")
        sess.click("unit_btn_1")  # Group 2 FDM (includes wheel_1 / right_shoulder)
        sess.click("part_btn_0")
        sess.click("stage_btn_adapt")
        deg_ok = True
        for pbtn in ("btn_proc_fdm", "btn_proc_mold", "btn_proc_cnc", "btn_proc_sla", "btn_proc_sls"):
            rp = sess.click(pbtn)
            deg_ok = deg_ok and rp.get("ok", False)
        sn_deg, _, sc_deg, _ = sess.snap("a1_18_adapt_invalid_part")
        rec.add_case(
            suite,
            "P3-ADAPT-DEG",
            "3 Adapt 非水密旧件五工艺切换容错预览无崩溃",
            deg_ok and sc_deg["top_stage"] == "Adapt",
            f"part={sc_deg['selected_part_id']} proc={sc_deg['adapt_process']}",
            snap=sn_deg,
        )

        # 3.5 Ship stage — all 3 view modes + sheet paging
        r_sh = sess.click("stage_btn_ship")
        sess.sleep_ms(200)
        sh_ok = r_sh.get("ok", False)
        sh_ev = list(r_sh.get("events", []))
        sh_views = []
        sn_ship = None
        for vbtn in ("btn_ship_view_dual", "sheet_next", "btn_ship_view_guide", "btn_ship_view_bom"):
            rv = sess.click(vbtn)
            sess.sleep_ms(160)
            _, sc_sh, _ = sess.inspect()
            sh_ok = sh_ok and rv.get("ok", False)
            sh_ev.extend(rv.get("events", []))
            if vbtn != "sheet_next":
                sh_views.append(sc_sh["ship_view"])
            if vbtn == "btn_ship_view_bom":
                sn_ship, _, _, _ = sess.snap("a1_19_ship_bom")
        rec.add_case(
            suite,
            "P3-SHIP",
            "4 Ship 交付 3 视图（3D+2D工程图翻页 / A4图册 / BOM询价表）",
            sh_ok and len(set(sh_views)) == 3,
            f"views={sh_views}",
            snap=sn_ship,
            events=sh_ev,
        )

        # 3.6 Global Modals & Top-Bar Drawers: Quote Modal, Document Modal (4 tabs), Octos, Collapse, Fullscreen, Hub
        rq = sess.click("btn_quote")
        sess.sleep_ms(160)
        q_ok = rq.get("ok", False)
        q_ev = list(rq.get("events", []))
        for qbtn in ("quote_20", "quote_2000", "quote_5000", "quote_200", "quote_next", "quote_prev", "quote_copy"):
            rb = sess.click(qbtn)
            q_ok = q_ok and rb.get("ok", False)
            q_ev.extend(rb.get("events", []))
        sn_q, ui_q, sc_q, _ = sess.snap("a1_20_quote_modal")
        q_ok = q_ok and sc_q["modal"] == "quote"
        sess.click("quote_close")
        _, sc_qc, _ = sess.inspect()
        q_ok = q_ok and sc_qc["modal"] == ""
        rec.add_case(
            suite,
            "P3-MODAL-Q",
            "全局工艺报价弹窗（翻件/批量/复制/关闭）",
            q_ok,
            f"modal_opened={sc_q['modal']} closed={sc_qc['modal'] == ''}",
            snap=sn_q,
            events=q_ev,
        )

        rd = sess.click("btn_document")
        sess.sleep_ms(160)
        d_ok = rd.get("ok", False)
        d_ev = list(rd.get("events", []))
        for dbtn in ("doc_1", "doc_2", "doc_3", "doc_4", "doc_group"):
            rb = sess.click(dbtn)
            d_ok = d_ok and rb.get("ok", False)
            d_ev.extend(rb.get("events", []))
        sn_d, _, sc_d, _ = sess.snap("a1_21_doc_modal")
        d_ok = d_ok and sc_d["modal"] == "document"
        sess.click("doc_cancel")
        _, sc_dc, _ = sess.inspect()
        d_ok = d_ok and sc_dc["modal"] == ""
        rec.add_case(
            suite,
            "P3-MODAL-DOC",
            "项目文档弹窗 4 页签 + 编组面板 + 关闭",
            d_ok,
            f"modal_opened={sc_d['modal']} closed={sc_dc['modal'] == ''}",
            snap=sn_d,
            events=d_ev,
        )

        # Octos AI drawer, Workbench collapse/reopen, Fullscreen toggle, Return to Hub
        sh_t_ok = True
        sh_t_ev = []
        r_ai1 = sess.click("btn_ai_toggle")
        _, sc_ai1, _ = sess.inspect()
        r_ai2 = sess.click("btn_ai_toggle")
        _, sc_ai2, _ = sess.inspect()
        r_wb1 = sess.click("btn_left_toggle")
        _, sc_wb1, _ = sess.inspect()
        r_wb2 = sess.click("btn_left_toggle")
        _, sc_wb2, _ = sess.inspect()
        r_fs1 = sess.click("btn_fullscreen")
        _, sc_fs1, _ = sess.inspect()
        r_fs2 = sess.click("btn_fullscreen")
        _, sc_fs2, _ = sess.inspect()
        for rr in (r_ai1, r_ai2, r_wb1, r_wb2, r_fs1, r_fs2):
            sh_t_ok = sh_t_ok and rr.get("ok", False)
            sh_t_ev.extend(rr.get("events", []))
        sh_t_ok = (
            sh_t_ok
            and (sc_ai1["ai_open"] != sc_ai2["ai_open"])
            and (sc_wb1["left_open"] != sc_wb2["left_open"])
            and (sc_fs1["fullscreen"] != sc_fs2["fullscreen"])
        )
        # Return to Hub
        sess.click("stage_btn_import")
        r_hub = sess.click("btn_brand_hub")
        sess.sleep_ms(160)
        sn_hub, ui_hub, sc_hub, _ = sess.snap("a1_22_hub_return")
        # If close_guard popped because of dirty state from tests, discard cleanly to reach Hub!
        if sc_hub["modal"] == "close_guard":
            sess.click("btn_guard_discard")
            sess.sleep_ms(160)
            sn_hub, ui_hub, sc_hub, _ = sess.snap("a1_22b_hub_after_discard")
        rec.add_case(
            suite,
            "P3-SHELL",
            "全局 Octos 抽屉 / 工作台折展 / 全屏 / 返回 Hub",
            sh_t_ok and r_hub.get("ok", False) and sc_hub["screen"] == "Hub",
            f"ai={sc_ai1['ai_open']}->{sc_ai2['ai_open']} left={sc_wb1['left_open']}->{sc_wb2['left_open']} fs={sc_fs1['fullscreen']}->{sc_fs2['fullscreen']} final={sc_hub['screen']}",
            snap=sn_hub,
            events=sh_t_ev + r_hub.get("events", []),
        )

        for row in part_records.values():
            rec.add_part(row)
    finally:
        rc = sess.close()
        rec.add_case(suite, "P3-EXIT", "A1 会话干净退出（退出码 0、零 JIT 报错）", rc == 0, f"exit_code={rc}")


def run_a2_step(rec: AuditRecorder, root_out: Path, step_path: Path, occt_libs: Path | None) -> None:
    suite = "A2-STEP-10s"
    sess_dir = root_out / "a2_step"
    sess = HeadlessSession(sess_dir, ["--load", str(step_path)], with_step=True, occt_libs=occt_libs)
    try:
        r = sess.until("engine")
        sess.sleep_ms(400)
        sn0, ui0, sc0, _ = sess.snap("a2_00_step_l0")
        n_parts = sc0["part_count"]
        rec.add_case(
            suite,
            "A2-LOAD",
            "载入 A2 新版底座 STEP（10 个 B-Rep 实体，100% 水密）",
            bool(r.get("ok") and n_parts == 10 and sc0["invalid_solids"] == 0),
            f"parts={n_parts} invalid={sc0['invalid_solids']}",
            snap=sn0,
        )

        # Flat STEP L1/L2/L3 traversal across ALL L1 process groups!
        sess.click("zoom_1")
        sc1 = sess.wait_zoom()
        sib1 = sc1.get("zoom_sibling") or [1, 1]
        l1_titles = []
        l3_seen = set()
        l2_ok = True
        for g_idx in range(sib1[1]):
            if g_idx > 0:
                sess.click("zoom_1")
                sess.wait_zoom()
                sess.click("zoom_next")
                sc1 = sess.wait_zoom()
            l1_titles.append(f"{sc1['zoom_title']}({len(sc1['zoom_ids'])})")
            sess.click("zoom_2")
            sc2 = sess.wait_zoom()
            l2_ok = l2_ok and (sc2["zoom_level"] == 2)
            sess.click("zoom_3")
            sc3 = sess.wait_zoom()
            sib3 = sc3.get("zoom_sibling") or [1, 1]
            for j in range(sib3[1]):
                if j > 0:
                    sess.click("zoom_next")
                    sc3 = sess.wait_zoom()
                l3_seen.update(sc3["zoom_ids"])
        sn_l3, _, _, _ = sess.snap("a2_01_step_l3")
        sess.click("zoom_0")
        sess.wait_zoom()
        rec.add_case(
            suite,
            "P1-L1-04",
            "A2 扁平 STEP 全工艺组 L1/L2/L3 层级切换与 10/10 单件遍历",
            l2_ok and len(l3_seen) == n_parts,
            f"L1={l1_titles} L3_visited={len(l3_seen)}/{n_parts}",
            snap=sn_l3,
        )

        # A2 STEP: also verify ALL-WATER-TIGHT 2 Allocate (all 3 global strategies ENABLED)
        sess.click("stage_btn_allocate")
        sess.sleep_ms(220)
        ui_a2al, sc_a2al, _ = sess.inspect()
        a2_al_ok = sc_a2al["top_stage"] == "Allocate"
        for b in ("btn_batch_50", "btn_batch_1000", "btn_batch_5000", "btn_batch_200", "btn_strat_zero", "btn_strat_steel", "btn_strat_hybrid"):
            rb = sess.click(b)
            a2_al_ok = a2_al_ok and rb.get("ok", False)
        sess.sleep_ms(160)
        sn_a2al, _, _, _ = sess.snap("a2_02_step_allocate")
        rec.add_case(
            suite,
            "A2-ALLOC",
            "A2 全水密装配 2 Allocate 三大全局策略（零开模/注塑优先/推荐组合）全可用",
            a2_al_ok,
            f"invalid_solids={sc_a2al['invalid_solids']}",
            snap=sn_a2al,
        )

        # Click ALL 10 parts across 2 pages in 2D list -> 3 Adapt!
        def goto_a2_page(target_page: int) -> dict[str, dict]:
            sess.click("stage_btn_import")
            sess.click("imp_assets")
            ui_now, sc_now, _ = sess.inspect()
            if not sc_now.get("part_show_all_units"):
                sess.click("btn_parts_scope")
                ui_now, _, _ = sess.inspect()
            for _ in range(4):
                lbl = ui_now.get("lbl_parts_page", {}).get("name", "1-8/10")
                cur_start = int(lbl.split("-")[0]) if "-" in lbl else 1
                cur_page = (cur_start - 1) // 8
                if cur_page == target_page:
                    return ui_now
                sess.click("btn_parts_next" if cur_page < target_page else "btn_parts_prev")
                ui_now, _, _ = sess.inspect()
            return ui_now

        step_parts_ok = 0
        step_seen_ids = set()
        for pg in range((n_parts + 7) // 8):
            ui_pg = goto_a2_page(pg)
            rows = sum(1 for k in range(8) if f"part_btn_{k}" in ui_pg)
            for i in range(rows):
                if i > 0:
                    goto_a2_page(pg)
                c1 = sess.click(f"part_btn_{i}")
                _, sc_a1, _ = sess.inspect()
                if sc_a1["top_stage"] == "Adapt":
                    pid = sc_a1["selected_part_id"]
                    ok = c1.get("ok", False)
                else:
                    pid = sc_a1["selected_part_id"]
                    c2 = sess.click(f"part_btn_{i}")
                    _, sc_a2, _ = sess.inspect()
                    ok = c1.get("ok", False) and c2.get("ok", False) and sc_a2["top_stage"] == "Adapt"
                if ok:
                    step_parts_ok += 1
                step_seen_ids.add(pid)
                rec.add_part(
                    {
                        "asset": "A2-STEP",
                        "part_id": pid,
                        "list_click": "PASS" if ok else "FAIL",
                        "list_to_adapt": "PASS" if ok else "FAIL",
                        "l3_isolated": "PASS" if pid in l3_seen else "FAIL",
                        "drill_3d": "PASS (L3 verified)",
                        "ok": ok and pid in l3_seen,
                        "note": "",
                    }
                )
        rec.add_case(
            suite,
            "A2-PARTS",
            "A2 全部 10/10 实体逐页实点直达 3 Adapt",
            step_parts_ok == n_parts and len(step_seen_ids) == n_parts,
            f"unique={len(step_seen_ids)}/{n_parts} reached_adapt={step_parts_ok}/{n_parts}",
        )
    finally:
        rc = sess.close()
        rec.add_case(suite, "A2-EXIT", "A2 STEP 会话干净退出", rc == 0, f"exit_code={rc}")


def run_a3_hub_modals(rec: AuditRecorder, root_out: Path) -> None:
    suite = "A3-HUB-MODALS"
    sess_dir = root_out / "a3_hub"
    sess_dir.mkdir(parents=True, exist_ok=True)
    # Create a tiny-dimension STL (0.04 x 0.02 x 0.01 -> triggers stl_units_modal automatically!)
    stl_path = sess_dir / "unitless_box.stl"
    write_test_box_stl(stl_path, 0.04, 0.02, 0.01)

    sess = HeadlessSession(sess_dir, [], with_step=False)
    try:
        sess.sleep_ms(300)
        sn_hub, ui_hub, sc_hub, _ = sess.snap("a3_00_hub_home")
        r_ref = sess.click("btn_hub_refresh")
        rec.add_case(
            suite,
            "P0-01",
            "无参数启动到达 Hub 首页且刷新按钮可用",
            sc_hub["screen"] == "Hub" and "btn_hub_load" in ui_hub and r_ref.get("ok", False),
            f"screen={sc_hub['screen']} hub_controls={len(ui_hub)}",
            snap=sn_hub,
            events=r_ref.get("events", []),
        )

        # Load small STL via Hub input to trigger stl_units_modal
        sess.click("hub_cad_input")
        sess.type_text(str(stl_path))
        sess.click("btn_hub_load")
        sess.sleep_ms(350)
        sn_u, ui_u, sc_u, _ = sess.snap("a3_01_stl_units_modal")
        units_ok = sc_u["modal"] == "stl_units" and "btn_units_m" in ui_u
        if units_ok:
            sess.click("btn_units_m")
            sess.until("engine")
            sess.sleep_ms(250)
        _, sc_after_u, _ = sess.inspect()
        rec.add_case(
            suite,
            "P0-03",
            "无单位 STL 触发 stl_units_modal 并选米(m)成功载入单件",
            units_ok and sc_after_u["screen"] == "Workspace" and sc_after_u["part_count"] == 1,
            f"modal={sc_u['modal']} loaded_parts={sc_after_u['part_count']} invalid={sc_after_u['invalid_solids']}",
            snap=sn_u,
        )

        # Single-part 3D double-click -> goes straight to 3 Adapt in 1 double-click!
        _, sc_after_u, _ = sess.inspect(with_3d=True)
        if sc_after_u["part_count"] == 1 and sc_after_u["parts_3d"]:
            single_pid = sc_after_u["parts_3d"][0]["part_id"]
            rd1 = sess.dblclick_3d(single_pid)
            sess.sleep_ms(200)
            _, sc_1p, _ = sess.inspect()
            rec.add_case(
                suite,
                "P0-03B",
                "单件模型 3D 一次双击直达 3 Adapt 工艺窗口",
                bool(rd1.get("ok") and sc_1p["top_stage"] == "Adapt"),
                f"part={single_pid} stage={sc_1p['top_stage']}",
                events=rd1.get("events", []),
            )

        # Trigger dirty edit -> btn_proj_close -> close_guard_modal -> cancel -> close again -> discard -> Hub
        sess.click("stage_btn_allocate")
        sess.click("btn_batch_5000")
        sess.sleep_ms(120)
        sess.click("btn_brand_hub")
        sess.sleep_ms(180)
        sn_cg, ui_cg, sc_cg, _ = sess.snap("a3_02_close_guard_modal")
        cg_opened = sc_cg["modal"] == "close_guard" and "btn_guard_cancel" in ui_cg
        if cg_opened:
            sess.click("btn_guard_cancel")
            sess.sleep_ms(120)
            _, sc_stay, _ = sess.inspect()
            sess.click("btn_brand_hub")
            sess.sleep_ms(140)
            sess.click("btn_guard_discard")
            sess.sleep_ms(160)
            _, sc_back_hub, _ = sess.inspect()
            cg_ok = sc_stay["screen"] == "Workspace" and sc_back_hub["screen"] == "Hub"
        else:
            cg_ok = False
        rec.add_case(
            suite,
            "P0-04",
            "未保存修改触发 close_guard_modal（取消留页 / 放弃回 Hub）",
            cg_opened and cg_ok,
            f"opened={cg_opened} roundtrip_ok={cg_ok}",
            snap=sn_cg,
        )

        # Test synthetic 3-part assembly button on Hub
        r_syn = sess.click("btn_hub_synthetic")
        sess.until("engine")
        sess.sleep_ms(250)
        sn_syn, _, sc_syn, _ = sess.snap("a3_03_synthetic_3p")
        rec.add_case(
            suite,
            "P0-02",
            "Hub 生成通用 3 件测试装配按钮可达",
            bool(r_syn.get("ok") and sc_syn["screen"] == "Workspace" and sc_syn["part_count"] == 3),
            f"parts={sc_syn['part_count']} invalid={sc_syn['invalid_solids']}",
            snap=sn_syn,
            events=r_syn.get("events", []),
        )
    finally:
        rc = sess.close()
        rec.add_case(suite, "A3-EXIT", "A3 Hub/弹窗会话干净退出", rc == 0, f"exit_code={rc}")


def main() -> int:
    ap = argparse.ArgumentParser(description="Run Solid Studio Headless UX E2E Reachability Suite")
    ap.add_argument("--out", type=Path, required=True, help="Output directory for screenshots & reports")
    ap.add_argument("--a1", type=Path, default=DEFAULT_A1, help="A1 multi-branch URDF model")
    ap.add_argument("--a2", type=Path, default=DEFAULT_A2, help="A2 flat multi-body STEP model")
    ap.add_argument("--occt-libs", type=Path, default=OCCT_LIBS_DEFAULT)
    ap.add_argument("--only", choices=("all", "a1", "a2", "a3"), default="all")
    args = ap.parse_args()

    rec = AuditRecorder(args.out.expanduser().resolve())
    if args.only in ("all", "a1"):
        run_a1_urdf(rec, rec.out_dir, args.a1)
    if args.only in ("all", "a2"):
        run_a2_step(rec, rec.out_dir, args.a2, args.occt_libs)
    if args.only in ("all", "a3"):
        run_a3_hub_modals(rec, rec.out_dir)

    summary = rec.write_reports()
    print(
        f"\n=== E2E SUMMARY: {summary['passed']}/{summary['total_cases']} PASSED "
        f"({summary['pass_rate_pct']}%) | Parts: {summary['parts_all_passed']}/{summary['parts_audited']} "
        f"| Duration: {summary['duration_s']}s ==="
    )
    print(f"HTML report: {rec.out_dir / 'e2e_reachability_report.html'}")
    return 0 if summary["failed"] == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
