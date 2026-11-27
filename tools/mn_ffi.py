"""ctypes bridge to the MaelstromNavigation Rust core. Optional: falls back to None."""

from __future__ import annotations

import ctypes
import os
from ctypes import POINTER, c_double, c_int32, c_size_t
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT = ROOT / "target" / "debug" / "maelstrom_navigation.dll"


def library():
    """Return the loaded library, or None when no built bridge is available."""
    path = Path(os.environ.get("MAELSTROM_NAV_FFI", str(DEFAULT)))
    if not path.is_file():
        return None
    lib = ctypes.CDLL(str(path))
    lib.mn_route_validate.argtypes = [c_size_t] + [POINTER(c_double)] * 4
    lib.mn_route_validate.restype = c_int32
    lib.mn_direction_heading.argtypes = (
        [c_double, c_size_t]
        + [POINTER(c_double)] * 3
        + [
            c_double,
            c_int32,
        ]
    )
    lib.mn_direction_heading.restype = c_double
    return lib


def route_valid(points) -> bool | None:
    lib = library()
    if lib is None:
        return None
    values = [
        [float(getattr(p, name)) for p in points]
        for name in ("x", "y", "z", "clearance")
    ]
    buffers = [(c_double * len(points))(*column) for column in values]
    return bool(lib.mn_route_validate(len(points), *buffers))


def direction_heading(
    goal: float, influences, previous: float | None = None
) -> float | None:
    lib = library()
    if lib is None:
        return None
    columns = [
        (c_double * len(influences))(
            *[float(getattr(item, name)) for item in influences]
        )
        for name in ("heading", "weight", "confidence")
    ]
    return float(
        lib.mn_direction_heading(
            float(goal),
            len(influences),
            *columns,
            float(previous or 0.0),
            int(previous is not None),
        )
    )
