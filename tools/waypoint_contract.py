"""Compatibility shim: implementation moved to MaelstromNavigation/python/contracts/waypoint_contract.py."""

import importlib.util
import sys
from pathlib import Path

_ROOT = Path(__file__).resolve().parents[1]
_TARGET = (
    _ROOT / "MaelstromNavigation" / "python" / "contracts" / "waypoint_contract.py"
)
_SPEC = importlib.util.spec_from_file_location(
    "_maelstromnav_waypoint_contract", _TARGET
)
_MODULE = importlib.util.module_from_spec(_SPEC)
sys.modules[_SPEC.name] = _MODULE
_SPEC.loader.exec_module(_MODULE)
sys.modules[__name__] = _MODULE
for _key, _value in vars(_MODULE).items():
    if not _key.startswith("_"):
        globals()[_key] = _value
