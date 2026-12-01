#!/usr/bin/env python
"""Mechanical GlassBox checker and ratchet gate for Maelstrom Rust crates (`PROP-GLASSBOX-01`).

Enforces five mechanical invariants over Rust workspace members listed in `Cargo.toml`:
1. Crate profiles & exact-set dependency-direction ratchet: every crate declares
   `[package.metadata.maelstrom] profile = "kernel" | "control" | "presentation" | "tooling"`,
   and `dep_direction_violations` in `tools/glassbox_baseline.json` is checked as an exact set
   (`kernel` < `control` < `presentation` == `tooling`; new violations fail, resolved baseline
   violations must be removed).
2. Native dependency boundary (`native-policy.toml`): every resolved Cargo package declaring
   `links` or depending directly on a native build-tool crate (`cc`, `cmake`, `pkg-config`,
   `vcpkg`, `bindgen`) must be pinned at its exact version with `justification` and allowed
   nearest-workspace `owning_adapter` crates (pure `kernel` crates `maelstrom-core`,
   `maelstrom-w101`, `maelstrom-navigation` may not own C/FFI build dependencies).
3. Zero stubs: non-test workspace Rust sources must contain zero `todo!()` or `unimplemented!()`.
4. Hot-path zero-alloc & zero-lock invariant: functions tagged `/// hot_path` or
   `#[doc = "hot_path"]` must contain zero heap allocations, clones, unwraps, or lock acquisitions
   inside their bodies.
5. Per-crate count ratchets (`tools/glassbox_baseline.json`): non-test counts for
   `.unwrap()` / `.expect()` (exempting `// INFALLIBLE:`), undocumented `unsafe`
   (paired with `// SAFETY:` or `/// # Safety`), and ambient clock/env/thread-spawn calls
   (exempting bootstrap entrypoints `main.rs`, `*_main.rs`, `build.rs`, `bin/*` or explicit
   `#[allow(ambient_authority)]` / `// ALLOWED_AMBIENT:`) may stay flat or shrink, never grow.
"""

from __future__ import annotations

import argparse
from collections import defaultdict, deque
from dataclasses import dataclass
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
BASELINE_REL = "tools/glassbox_baseline.json"
NATIVE_POLICY_REL = "native-policy.toml"
NATIVE_BUILD_TOOLS = frozenset({"cc", "cmake", "pkg-config", "vcpkg", "bindgen"})
PURE_KERNEL_NO_NATIVE = frozenset(
    {"maelstrom-core", "maelstrom-w101", "maelstrom-navigation"}
)

PROFILE_RANK = {
    "kernel": 0,
    "control": 1,
    "presentation": 2,
    "tooling": 2,
}

# Precompiled lexical patterns executed over comment/string/cfg(test)-masked Rust code.
STUB_RE = re.compile(r"\b(?:todo|unimplemented)\s*!")
UNWRAP_RE = re.compile(r"\.(?:unwrap|expect)\s*\(")
UNSAFE_RE = re.compile(r"\bunsafe\b")
AMBIENT_RE = re.compile(
    r"\b(?:(?:std\s*::\s*time\s*::\s*)?(?:SystemTime|Instant)\s*::\s*now"
    r"|(?:std\s*::\s*)?env\s*::\s*(?:var|var_os|set_var|remove_var|temp_dir|current_dir)"
    r"|(?:std\s*::\s*)?thread\s*::\s*spawn)\b"
)
HOT_PATH_BANNED_RE = re.compile(
    r"(?:\bvec\s*!"
    r"|\bVec\s*::\s*(?:new|with_capacity|from_elem)\b"
    r"|\bString\s*::\s*(?:new|from|with_capacity)\b"
    r"|\bformat\s*!"
    r"|\.(?:to_string|to_owned|clone|into_boxed_slice|collect|unwrap|expect|lock|read|write)\s*\("
    r"|\b(?:Box|Arc|Rc|Mutex|RwLock)\s*::\s*(?:new|pin)\b"
    r"|\b(?:HashMap|BTreeMap|HashSet|BTreeSet)\s*::\s*(?:new|with_capacity|from)\b)"
)
PATH_ATTR_RE = re.compile(r'#\[\s*path\s*=\s*"([^"]+)"\s*\]')
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
MOD_TEST_LINE_RE = re.compile(r"^\s*mod\s+tests?\s*\{")
FN_HEADER_RE = re.compile(r"\bfn\s+[A-Za-z_][A-Za-z0-9_]*")

BOOTSTRAP_FILES = {"main.rs", "build.rs"}


@dataclass(frozen=True)
class CrateSpec:
    name: str
    root_dir: Path
    profile: str
    internal_deps: tuple[str, ...]
    resolved_manifest: Path


@dataclass
class CrateMetrics:
    unwrap_expect: int = 0
    undocumented_unsafe: int = 0
    ambient_authority: int = 0


def mask_rust_code(text: str) -> str:
    """Replace comments, string literals, raw strings, and char literals with spaces, preserving newlines."""
    n = len(text)
    out = list(text)
    i = 0

    def blank_range(start: int, end: int) -> None:
        for idx in range(start, end):
            if out[idx] != "\n":
                out[idx] = " "

    while i < n:
        ch = text[i]
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            start = i
            i += 2
            while i < n and text[i] != "\n":
                i += 1
            blank_range(start, i)
            continue

        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            start = i
            depth = 1
            i += 2
            while i < n and depth > 0:
                if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    i += 2
                elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    i += 2
                else:
                    i += 1
            blank_range(start, i)
            continue

        if ch == "r" or (ch == "b" and i + 1 < n and text[i + 1] == "r"):
            prev_is_ident = i > 0 and (text[i - 1].isalnum() or text[i - 1] == "_")
            if not prev_is_ident:
                prefix_end = i + (2 if ch == "b" else 1)
                j = prefix_end
                hashes = 0
                while j < n and text[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and text[j] == '"':
                    start = i
                    i = j + 1
                    closing = '"' + ("#" * hashes)
                    end_idx = text.find(closing, i)
                    i = n if end_idx == -1 else end_idx + len(closing)
                    blank_range(start, i)
                    continue

        if ch == '"' or (
            ch == "b"
            and i + 1 < n
            and text[i + 1] == '"'
            and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"))
        ):
            start = i
            i += 2 if ch == "b" else 1
            while i < n:
                if text[i] == "\\" and i + 1 < n:
                    i += 2
                elif text[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
            blank_range(start, i)
            continue

        if ch == "'" or (
            ch == "b"
            and i + 1 < n
            and text[i + 1] == "'"
            and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"))
        ):
            quote_idx = i + 1 if ch == "b" else i
            if quote_idx + 1 < n and text[quote_idx + 1] == "\\":
                end_q = text.find("'", quote_idx + 2)
                if (
                    end_q != -1
                    and end_q - quote_idx <= 10
                    and "\n" not in text[quote_idx:end_q]
                ):
                    blank_range(i, end_q + 1)
                    i = end_q + 1
                    continue
            elif (
                quote_idx + 2 < n
                and text[quote_idx + 2] == "'"
                and text[quote_idx + 1] != "\n"
            ):
                blank_range(i, quote_idx + 3)
                i = quote_idx + 3
                continue

        i += 1

    return "".join(out)


def mask_cfg_test_items(masked: str) -> str:
    """Mask out any item annotated with `#[cfg(test)]` (preserving line breaks)."""
    chars = list(masked)
    n = len(chars)

    def blank_range(start: int, end: int) -> None:
        for idx in range(start, end):
            if chars[idx] != "\n":
                chars[idx] = " "

    pos = 0
    while True:
        match = CFG_TEST_RE.search(masked, pos)
        if not match:
            break
        start = match.start()
        i = match.end()
        while i < n:
            if chars[i] == "#":
                br_start = masked.find("[", i)
                if br_start == -1:
                    break
                depth = 1
                j = br_start + 1
                while j < n and depth > 0:
                    if chars[j] == "[":
                        depth += 1
                    elif chars[j] == "]":
                        depth -= 1
                    j += 1
                i = j
                continue
            if chars[i] == "{":
                depth = 1
                j = i + 1
                while j < n and depth > 0:
                    if chars[j] == "{":
                        depth += 1
                    elif chars[j] == "}":
                        depth -= 1
                    j += 1
                blank_range(start, j)
                pos = j
                break
            if chars[i] == ";":
                blank_range(start, i + 1)
                pos = i + 1
                break
            i += 1
        else:
            pos = match.end()

    cur = "".join(chars)
    lines = cur.splitlines(keepends=True)
    if any(MOD_TEST_LINE_RE.match(line) for line in lines):
        offset = 0
        for line in lines:
            if MOD_TEST_LINE_RE.match(line):
                brace = cur.find("{", offset)
                if brace != -1:
                    depth = 1
                    j = brace + 1
                    while j < n and depth > 0:
                        if chars[j] == "{":
                            depth += 1
                        elif chars[j] == "}":
                            depth -= 1
                        j += 1
                    blank_range(offset, j)
            offset += len(line)

    return "".join(chars)


def load_workspace_crates(root: Path) -> tuple[list[CrateSpec], list[str]]:
    errors: list[str] = []
    ws_toml = root / "Cargo.toml"
    if not ws_toml.is_file():
        return [], [f"missing workspace Cargo.toml at {ws_toml}"]
    ws_data = tomllib.loads(ws_toml.read_text(encoding="utf-8"))
    members = ws_data.get("workspace", {}).get("members", [])
    if not isinstance(members, list) or not members:
        return [], ["Cargo.toml missing [workspace].members"]

    raw_manifests: dict[Path, tuple[Path, dict]] = {}
    dir_to_name: dict[Path, str] = {}
    for rel in members:
        member_dir = (root / rel).resolve()
        mf = member_dir / "Cargo.toml"
        if not mf.is_file():
            errors.append(f"workspace member Cargo.toml missing: {rel}")
            continue
        data = tomllib.loads(mf.read_text(encoding="utf-8"))
        pkg_name = data.get("package", {}).get("name")
        if not pkg_name:
            errors.append(f"{rel}/Cargo.toml missing [package].name")
            continue
        raw_manifests[mf] = (member_dir, data)
        dir_to_name[member_dir] = pkg_name

    crates: list[CrateSpec] = []
    for mf, (member_dir, data) in sorted(
        raw_manifests.items(), key=lambda kv: kv[1][1]["package"]["name"]
    ):
        pkg_name = data["package"]["name"]
        meta = data.get("package", {}).get("metadata", {}).get("maelstrom", {})
        profile = meta.get("profile") if isinstance(meta, dict) else None
        if profile not in PROFILE_RANK:
            errors.append(
                f"{mf.relative_to(root).as_posix()}: missing or invalid [package.metadata.maelstrom] profile "
                f"(expected one of {sorted(PROFILE_RANK)}; got {profile!r})"
            )
            profile = "unknown"

        deps: list[str] = []
        for section in ("dependencies", "build-dependencies"):
            sec_map = data.get(section, {})
            if not isinstance(sec_map, dict):
                continue
            for dep_key, spec in sec_map.items():
                if isinstance(spec, dict) and "path" in spec:
                    dep_dir = (member_dir / spec["path"]).resolve()
                    target = dir_to_name.get(dep_dir, dep_key)
                    if target not in deps:
                        deps.append(target)

        crates.append(
            CrateSpec(
                name=pkg_name,
                root_dir=member_dir,
                profile=profile,
                internal_deps=tuple(sorted(deps)),
                resolved_manifest=mf,
            )
        )

    return crates, errors


def compute_dep_direction_violations(crates: list[CrateSpec]) -> list[str]:
    """Return sorted `from -> to` edges violating `kernel < control < presentation == tooling`."""
    by_name = {c.name: c for c in crates}
    violations: list[str] = []
    for crate in crates:
        from_rank = PROFILE_RANK.get(crate.profile)
        if from_rank is None:
            continue
        for dep_name in crate.internal_deps:
            dep = by_name.get(dep_name)
            if dep is None:
                continue
            to_rank = PROFILE_RANK.get(dep.profile)
            if to_rank is None:
                continue
            if from_rank < to_rank:
                violations.append(
                    f"{crate.name} ({crate.profile}) -> {dep.name} ({dep.profile})"
                )
    return sorted(violations)


def check_native_policy(
    root: Path,
    policy_path: Path | None = None,
    metadata_by_target: dict[str, dict] | None = None,
) -> list[str]:
    """Audit `native-policy.toml` against resolved Cargo metadata for each configured target."""
    p_path = policy_path or (root / NATIVE_POLICY_REL)
    lock_exists = (root / "Cargo.lock").is_file()
    if not p_path.is_file():
        if lock_exists:
            return [f"missing {NATIVE_POLICY_REL} while Cargo.lock is present"]
        return []

    policy = tomllib.loads(p_path.read_text(encoding="utf-8"))
    targets = policy.get("targets") or ["x86_64-pc-windows-msvc"]
    tooling_crates = set(policy.get("tooling_profile_crates") or [])
    raw_allowed = policy.get("allowed") or []

    errors: list[str] = []
    allowed_map: dict[tuple[str, str, str | None], set[str]] = {}
    for idx, entry in enumerate(raw_allowed):
        name = str(entry.get("name", "")).strip()
        version = str(entry.get("version", "")).strip()
        just = str(entry.get("justification", "")).strip()
        owners = entry.get("owning_adapter")
        target = entry.get("target")
        if not name or not version:
            errors.append(
                f"{NATIVE_POLICY_REL} [[allowed]][{idx}]: missing name/version"
            )
            continue
        if not just:
            errors.append(
                f"{NATIVE_POLICY_REL} {name} {version}: missing non-empty justification"
            )
        if (
            not isinstance(owners, list)
            or not owners
            or not all(isinstance(o, str) and o.strip() for o in owners)
        ):
            errors.append(
                f"{NATIVE_POLICY_REL} {name} {version}: missing non-empty owning_adapter list"
            )
            continue
        owner_set = {o.strip() for o in owners}
        illegal_kernel = owner_set & PURE_KERNEL_NO_NATIVE
        if illegal_kernel:
            errors.append(
                f"{NATIVE_POLICY_REL} {name} {version}: pure kernel crate(s) {sorted(illegal_kernel)} "
                f"may not own native C/FFI dependencies"
            )
        allowed_map[(name, version, str(target) if target else None)] = owner_set

    if errors:
        return errors

    for target in targets:
        if metadata_by_target is not None and target in metadata_by_target:
            meta = metadata_by_target[target]
        else:
            done = subprocess.run(
                [
                    "cargo",
                    "metadata",
                    "--offline",
                    "--format-version=1",
                    "--filter-platform",
                    target,
                ],
                cwd=str(root),
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            if done.returncode != 0:
                errors.append(
                    f"cargo metadata failed for target {target}: {(done.stderr or '').strip()}"
                )
                continue
            meta = json.loads(done.stdout)

        pkgs = {p["id"]: p for p in meta.get("packages", [])}
        ws_ids = set(meta.get("workspace_members", []))
        rev: dict[str, set[str]] = defaultdict(set)
        for node in meta.get("resolve", {}).get("nodes", []):
            nid = node["id"]
            for dep in node.get("deps", []):
                rev[dep["pkg"]].add(nid)

        def nearest_ws(start_id: str) -> list[str]:
            found: set[str] = set()
            seen = {start_id}
            queue = deque([start_id])
            while queue:
                cur = queue.popleft()
                if cur in ws_ids and cur != start_id:
                    found.add(pkgs[cur]["name"])
                    continue
                for parent in rev.get(cur, ()):
                    if parent not in seen:
                        seen.add(parent)
                        queue.append(parent)
            return sorted(found)

        for pid, pkg in sorted(
            pkgs.items(), key=lambda kv: (kv[1]["name"], kv[1]["version"])
        ):
            if pid not in rev and pid not in ws_ids:
                continue
            dep_names = {d["name"] for d in pkg.get("dependencies", [])}
            is_native = bool(pkg.get("links")) or bool(dep_names & NATIVE_BUILD_TOOLS)
            if not is_native:
                continue
            name = pkg["name"]
            version = pkg["version"]
            owners = nearest_ws(pid)
            if not owners:
                continue
            permitted = allowed_map.get((name, version, target)) or allowed_map.get(
                (name, version, None)
            )
            if permitted is None:
                errors.append(
                    f"native-policy undeclared package on {target}: {name} {version} "
                    f"(reached by {owners}); pin in {NATIVE_POLICY_REL} after 4-vector review"
                )
                continue
            unauthorized = [
                o for o in owners if o not in permitted and o not in tooling_crates
            ]
            if unauthorized:
                errors.append(
                    f"native-policy unauthorized reacher on {target}: {name} {version} "
                    f"reached by {unauthorized} (allowed owning_adapter={sorted(permitted)})"
                )

    return errors


def collect_crate_rust_files(root: Path, crate: CrateSpec) -> list[Path]:
    src_dir = crate.root_dir / "src"
    if not src_dir.is_dir():
        return []
    seen: set[Path] = set()
    ordered: list[Path] = []
    queue = sorted(p.resolve() for p in src_dir.rglob("*.rs"))
    root_resolved = root.resolve()

    while queue:
        path = queue.pop(0)
        if path in seen or not path.is_file():
            continue
        seen.add(path)
        ordered.append(path)
        text = path.read_text(encoding="utf-8", errors="replace")
        for rel_path in PATH_ATTR_RE.findall(text):
            candidate = (path.parent / rel_path).resolve()
            try:
                candidate.relative_to(root_resolved)
            except ValueError:
                continue
            if candidate.is_file() and candidate not in seen:
                queue.append(candidate)

    return ordered


def is_bootstrap_path(crate_root: Path, file_path: Path) -> bool:
    if file_path.name in BOOTSTRAP_FILES or file_path.name.endswith("_main.rs"):
        return True
    try:
        rel = file_path.relative_to(crate_root)
    except ValueError:
        return False
    return "bin" in rel.parts


def extract_hot_path_violations(
    rel_file: str, original: str, prod_masked: str
) -> list[str]:
    violations: list[str] = []
    orig_lines = original.splitlines()
    masked_lines = prod_masked.splitlines()
    if len(masked_lines) < len(orig_lines):
        masked_lines.extend([""] * (len(orig_lines) - len(masked_lines)))

    line_offsets: list[int] = []
    acc = 0
    for line in prod_masked.splitlines(keepends=True):
        line_offsets.append(acc)
        acc += len(line)

    n_lines = len(orig_lines)
    idx = 0
    while idx < n_lines:
        stripped = orig_lines[idx].strip()
        if stripped == "/// hot_path" or stripped == '#[doc = "hot_path"]':
            j = idx + 1
            while j < n_lines:
                s = orig_lines[j].strip()
                m_line = masked_lines[j]
                if not s or s.startswith("///") or s.startswith("#["):
                    j += 1
                    continue
                fn_match = FN_HEADER_RE.search(m_line)
                if not fn_match:
                    break
                start_offset = line_offsets[j] + fn_match.start()
                brace_open = prod_masked.find("{", start_offset)
                semicolon = prod_masked.find(";", start_offset)
                if brace_open == -1 or (semicolon != -1 and semicolon < brace_open):
                    break
                depth = 1
                k = brace_open + 1
                total_len = len(prod_masked)
                while k < total_len and depth > 0:
                    ch = prod_masked[k]
                    if ch == "{":
                        depth += 1
                    elif ch == "}":
                        depth -= 1
                    k += 1
                body = prod_masked[brace_open:k]
                banned_match = HOT_PATH_BANNED_RE.search(body)
                if banned_match:
                    rel_offset = body[: banned_match.start()].count("\n")
                    fn_line = j + 1 + rel_offset
                    violations.append(
                        f"hot_path banned alloc/lock/unwrap in {rel_file}:{fn_line}: {banned_match.group(0)}"
                    )
                idx = j
                break
        idx += 1

    return violations


def has_safety_comment(orig_lines: list[str], line_idx: int) -> bool:
    if "// SAFETY:" in orig_lines[line_idx]:
        return True
    lower = max(0, line_idx - 10)
    for k in range(line_idx - 1, lower - 1, -1):
        line = orig_lines[k]
        if "// SAFETY:" in line or "/// # Safety" in line or "// # Safety" in line:
            return True
    return False


def scan_crate(root: Path, crate: CrateSpec) -> tuple[CrateMetrics, list[str]]:
    metrics = CrateMetrics()
    hard_errors: list[str] = []

    for file_path in collect_crate_rust_files(root, crate):
        rel = file_path.relative_to(root).as_posix()
        original = file_path.read_text(encoding="utf-8", errors="replace")
        masked = mask_rust_code(original)
        prod_masked = mask_cfg_test_items(masked)

        orig_lines = original.splitlines()
        prod_lines = prod_masked.splitlines()
        n = min(len(orig_lines), len(prod_lines))

        bootstrap = is_bootstrap_path(crate.root_dir, file_path)
        allow_file_ambient = "#![allow(ambient_authority)]" in original

        hard_errors.extend(extract_hot_path_violations(rel, original, prod_masked))

        for idx in range(n):
            code = prod_lines[idx]
            if not code.strip():
                continue

            stub = STUB_RE.search(code)
            if stub:
                hard_errors.append(
                    f"stub forbidden ({stub.group(0)}) at {rel}:{idx + 1}"
                )

            unwraps = UNWRAP_RE.findall(code)
            if unwraps:
                prev_line = orig_lines[idx - 1] if idx > 0 else ""
                if (
                    "// INFALLIBLE:" not in orig_lines[idx]
                    and "// INFALLIBLE:" not in prev_line
                ):
                    metrics.unwrap_expect += len(unwraps)

            if UNSAFE_RE.search(code):
                if not has_safety_comment(orig_lines, idx):
                    metrics.undocumented_unsafe += 1

            if not bootstrap and not allow_file_ambient and AMBIENT_RE.search(code):
                prev_lines = orig_lines[max(0, idx - 3) : idx + 1]
                if not any(
                    "ALLOWED_AMBIENT" in ln or "allow(ambient_authority)" in ln
                    for ln in prev_lines
                ):
                    metrics.ambient_authority += 1

    return metrics, hard_errors


def load_baseline(path: Path) -> dict | None:
    if not path.is_file():
        return None
    return json.loads(path.read_text(encoding="utf-8"))


def check_workspace(
    root: Path,
    baseline_path: Path,
    strict: bool = True,
    exact_baseline: bool = False,
    metadata_by_target: dict[str, dict] | None = None,
) -> tuple[bool, dict[str, CrateMetrics], list[str], list[str]]:
    crates, load_errors = load_workspace_crates(root)
    hard_errors = list(load_errors)
    notices: list[str] = []

    dep_violations = set(compute_dep_direction_violations(crates))
    hard_errors.extend(check_native_policy(root, metadata_by_target=metadata_by_target))

    measured: dict[str, CrateMetrics] = {}
    for crate in crates:
        m, errs = scan_crate(root, crate)
        measured[crate.name] = m
        hard_errors.extend(errs)

    baseline = load_baseline(baseline_path)
    if baseline is None:
        if strict:
            hard_errors.append(
                f"missing GlassBox baseline {baseline_path.as_posix()}; run --update-baseline"
            )
        for edge in sorted(dep_violations):
            hard_errors.append(f"dependency-direction violation: {edge}")
    else:
        # 1. Exact-set ratchet on dependency-direction violations (must shrink, never drift or grow)
        base_dep_violations = set(baseline.get("dep_direction_violations", []))
        new_dep_edges = sorted(dep_violations - base_dep_violations)
        stale_dep_edges = sorted(base_dep_violations - dep_violations)
        for edge in new_dep_edges:
            hard_errors.append(f"dependency-direction violation: {edge}")
        for edge in stale_dep_edges:
            hard_errors.append(
                f"resolved dependency-direction baseline entry '{edge}' must be removed via --update-baseline"
            )

        # 2. Count-only non-increasing ratchets per crate
        crates_base = baseline.get("crates", {})
        for name, m in sorted(measured.items()):
            if name not in crates_base:
                hard_errors.append(
                    f"crate '{name}' missing from {BASELINE_REL}; run --update-baseline"
                )
                continue
            b = crates_base[name]
            for metric_key in (
                "unwrap_expect",
                "undocumented_unsafe",
                "ambient_authority",
            ):
                cur_val = getattr(m, metric_key)
                base_val = int(b.get(metric_key, 0))
                if cur_val > base_val:
                    hard_errors.append(
                        f"ratchet regression in {name}.{metric_key}: current {cur_val} > baseline {base_val}"
                    )
                elif cur_val < base_val:
                    msg = (
                        f"tightened {name}.{metric_key}: {base_val} -> {cur_val} "
                        f"(run --update-baseline to lock in)"
                    )
                    if exact_baseline:
                        hard_errors.append(msg)
                    else:
                        notices.append(msg)

        for stale_name in sorted(set(crates_base) - set(measured)):
            hard_errors.append(
                f"stale crate '{stale_name}' in {BASELINE_REL} no longer exists in workspace"
            )

    ok = len(hard_errors) == 0
    return ok, measured, hard_errors, notices


def write_baseline(
    baseline_path: Path,
    measured: dict[str, CrateMetrics],
    crates: list[CrateSpec],
    dep_violations: list[str],
    allow_increase: bool = False,
) -> tuple[bool, list[str]]:
    existing = load_baseline(baseline_path)
    errors: list[str] = []
    by_name = {c.name: c for c in crates}

    if existing is None and dep_violations and not allow_increase:
        for edge in dep_violations:
            errors.append(
                f"dependency-direction violation present on fresh baseline: {edge}"
            )
    elif existing and not allow_increase:
        prev_deps = set(existing.get("dep_direction_violations", []))
        added_deps = sorted(set(dep_violations) - prev_deps)
        for edge in added_deps:
            errors.append(
                f"refusing to add new dependency-direction violation '{edge}' without --allow-increase"
            )
        prev_crates = existing.get("crates", {})
        for name, m in measured.items():
            if name in prev_crates:
                for metric_key in (
                    "unwrap_expect",
                    "undocumented_unsafe",
                    "ambient_authority",
                ):
                    cur_val = getattr(m, metric_key)
                    prev_val = int(prev_crates[name].get(metric_key, 0))
                    if cur_val > prev_val:
                        errors.append(
                            f"refusing to raise {name}.{metric_key} from {prev_val} to {cur_val} without --allow-increase"
                        )
    if errors:
        return False, errors

    payload = {
        "schema_version": 2,
        "description": (
            "GlassBox baseline (PROP-GLASSBOX-01): exact-set ratchet on dep_direction_violations "
            "and monotonically non-increasing per-crate counts."
        ),
        "dep_direction_violations": sorted(dep_violations),
        "crates": {
            name: {
                "profile": by_name[name].profile,
                "unwrap_expect": m.unwrap_expect,
                "undocumented_unsafe": m.undocumented_unsafe,
                "ambient_authority": m.ambient_authority,
            }
            for name, m in sorted(measured.items())
        },
    }
    baseline_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return True, []


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--baseline", type=Path, default=None)
    parser.add_argument(
        "--strict",
        action="store_true",
        help="fail on any profile, dependency-direction, native-policy, stub, hot-path, or ratchet violation",
    )
    parser.add_argument(
        "--exact-baseline",
        action="store_true",
        help="also fail if a baseline count shrunk without updating glassbox_baseline.json",
    )
    parser.add_argument(
        "--update-baseline",
        action="store_true",
        help="write current metrics to glassbox_baseline.json (never raises counts unless --allow-increase)",
    )
    parser.add_argument(
        "--allow-increase",
        action="store_true",
        help="permit --update-baseline to raise counts (explicit owner override only)",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()
    baseline_path = args.baseline.resolve() if args.baseline else (root / BASELINE_REL)

    if args.update_baseline:
        crates, errs = load_workspace_crates(root)
        dep_violations = compute_dep_direction_violations(crates)
        errs.extend(check_native_policy(root))
        measured: dict[str, CrateMetrics] = {}
        for c in crates:
            m, cerrs = scan_crate(root, c)
            measured[c.name] = m
            errs.extend(cerrs)
        if errs:
            for e in errs:
                print(f"ERROR: {e}", file=sys.stderr)
            return 1
        ok, up_errs = write_baseline(
            baseline_path,
            measured,
            crates,
            dep_violations,
            allow_increase=args.allow_increase,
        )
        for e in up_errs:
            print(f"ERROR: {e}", file=sys.stderr)
        if ok:
            print(f"glassbox: updated {baseline_path.relative_to(root).as_posix()}")
        return 0 if ok else 1

    ok, measured, errors, notices = check_workspace(
        root,
        baseline_path,
        strict=args.strict or True,
        exact_baseline=args.exact_baseline,
    )
    for note in notices:
        print(f"glassbox note: {note}")
    for err in errors:
        print(f"glassbox VIOLATION: {err}", file=sys.stderr)
    total_unw = sum(m.unwrap_expect for m in measured.values())
    total_unsafe = sum(m.undocumented_unsafe for m in measured.values())
    total_amb = sum(m.ambient_authority for m in measured.values())
    print(
        f"glassbox check: {'PASS' if ok else 'FAIL'} "
        f"({len(measured)} crates, unwrap_expect={total_unw}, "
        f"undocumented_unsafe={total_unsafe}, ambient={total_amb})"
    )
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
