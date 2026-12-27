#!/usr/bin/env python3
"""Check an issued 05_sla directory with an independent CTB v2 and SLD1 reader.

This is an archive consistency test. It makes no statement about suitability
for a specific printer, resin or exposure recipe. See the file layout at
https://github.com/cbiffle/catibo/blob/master/doc/cbddlp-ctb.adoc
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import struct


def require(ok, message):
    if not ok:
        raise ValueError(message)


def runs(payload, pixels):
    """Decode binary RLE7 to a sequence of transitions in a scanline stream."""
    i = offset = 0
    on = False
    while i < len(payload):
        tag = payload[i]
        i += 1
        value = tag & 127
        require(value in (0, 127), "Unexpected intermediate gray value")
        length = 1
        if tag >= 128:
            require(i < len(payload), "Missing run length")
            first = payload[i]
            require(first < 240, "Invalid run prefix")
            size = 1 + (first >= 128) + (first >= 192) + (first >= 224)
            require(i + size <= len(payload), "Truncated run")
            length = int.from_bytes(payload[i:i + size], "big") & ((1 << (7 * size)) - 1)
            i += size
        require(length and offset + length <= pixels, "Exposure outside of panel")
        if bool(value) != on:
            yield offset
            on = bool(value)
        offset += length
    require(offset == pixels, "Incomplete image")
    if on:
        yield offset


def verify(directory, part, audit):
    name = part["part_id"]
    base = directory.parent
    sld = (base / part["sld_slice_file"]).read_bytes()
    require(hashlib.sha256(sld).hexdigest() == audit["sld_sha256"], f"{name} SLD1 digest")
    magic, version, n, physical, width, height, pitch, dz, flags = struct.unpack_from("<4sIIIHHffI", sld)
    require(magic == b"SLD1" and version == 1 and n == physical == part["total_layers"], "Layer count")
    require(n == audit["physical_layer_count"] == audit["sliced_layer_count"], "Audit count")
    require(math.isclose(dz, part["layer_height_mm"], abs_tol=1e-6), "Layer height")
    total_rects, total_vectors = struct.unpack_from("<II", sld, 56)
    rect_base = 64 + 32 * n
    require(len(sld) == rect_base + 12 * total_rects + 20 * total_vectors, "SLD1 size")
    laser = bool(flags & 8)
    if laser:
        require(not part["ctb_slice_file"] and total_vectors, "Wrong laser deliverable")
    else:
        data = (base / part["ctb_slice_file"]).read_bytes()
        profile = part["exposure_profile"]
        require(struct.unpack_from("<II", data) == (0x12FD0086, 2), "Unrecognized CTB version")
        scale, normal, bottom, pause, base_count, x, y, _, table, count = struct.unpack_from("<4f6I", data, 32)
        require((x, y, count) == (width, height, n) and scale == dz, "CTB resolution or count")
        require([x, y] == profile["resolution"] and n == profile["layer_count"], "Specification")
        for actual, field in ((normal, "normal_exposure_s"), (bottom, "bottom_exposure_s"),
                              (pause, "light_off_s"), (base_count, "bottom_layers")):
            require(math.isclose(actual, profile[field], abs_tol=1e-6), f"Specification {field}")
        offset = table + n * 36
    areas = []
    light = cursor = vectors = 0
    for i in range(n):
        z, thickness, area, force, start, size, vector_start, length = struct.unpack_from("<4f4I", sld, 64 + 32 * i)
        require(start == cursor and vector_start == vectors, "Invalid directory")
        cursor += size
        vectors += length
        require(thickness == dz and abs(z - (i + 0.5) * dz) < 0.0001 and force >= 0, "Invalid plane")
        boundaries = set()
        active = 0
        for j in range(start, start + size):
            x0, y0, x1, y1, role = struct.unpack_from("<4HB", sld, rect_base + j * 12)
            require(x0 < x1 <= width and y0 < y1 <= height and role <= 2, "Invalid rectangle")
            active += (y1 - y0) * (x1 - x0)
            if not laser:
                for row in range(y0, y1):
                    boundaries.symmetric_difference_update((row * width + x0, row * width + x1))
        require(math.isclose(area, active * pitch**2 / 100, abs_tol=0.0001), "SLD1 area")
        areas.append(area)
        light += active
        if not laser:
            pos, exp, delay, loc, size = struct.unpack_from("<fffII", data, table + i * 36)
            require(abs(pos - (i + 1) * dz) < 0.0001 and exp == (bottom if i < base_count else normal)
                    and pause == delay and loc == offset, f"Exposure on layer {i+1}")
            offset += size
            require(offset <= len(data), "Truncated CTB layer")
            decoded = list(runs(memoryview(data)[loc:offset], width * height))
            require(decoded == sorted(boundaries), f"Moved pixel on layer {i+1}")
            require(sum(decoded[1::2]) - sum(decoded[::2]) == active, "Overlapping masked regions")
    require(cursor == total_rects and vectors == total_vectors, "Unclaimed records")
    if not laser:
        require(offset == len(data) and light == profile["exposure_pixels"], "CTB totals")
    peak = areas.index(max(areas))
    require(peak + 1 == audit["peak_area_layer_1_based"] and math.isclose(areas[peak], audit["peak_area_cm2"],
            abs_tol=1e-6), "Peak area does not match audit")
    return dict(part=name, layers=n, mode="laser" if laser else "msla", peak=peak + 1,
                area_cm2=round(areas[peak], 4), exposed_pixels=light)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", type=Path, nargs="+")
    for directory in parser.parse_args().directories:
        doc = json.loads((directory / "sla_exposure_spec.json").read_text())
        audit = json.loads((directory / "sla_dfm_audit.json").read_text())
        by_id = {part["part_id"]: part for part in audit["parts"]}
        require(len(by_id) == len(doc["parts"]) == audit["part_count"] > 0, "SLA inventory")
        for part in doc["parts"]:
            print(json.dumps(verify(directory, part, by_id.pop(part["part_id"]))))


if __name__ == "__main__":
    main()
