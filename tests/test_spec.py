"""Guards for contracts/ (ADR-011).

Each test compares a claim in one contract file with another file or with the
repository, so the contracts cannot drift apart silently. Product-code guards
(routes, privilege checks, AC coverage) arrive with the first code PR.

Run: uv run --with pytest --with pyyaml --with jsonschema pytest tests/test_spec.py -q
"""
import json
import re
import subprocess
from pathlib import Path

import pytest
import yaml
from jsonschema import Draft202012Validator

REPO = Path(__file__).resolve().parent.parent
CONTRACTS = REPO / "contracts"


class StrictLoader(yaml.SafeLoader):
    """SafeLoader that refuses duplicate mapping keys (PyYAML keeps the last one silently)."""


def _no_duplicate_keys(loader, node, deep=False):
    mapping = {}
    for key_node, value_node in node.value:
        key = loader.construct_object(key_node, deep=deep)
        if key in mapping:
            raise yaml.constructor.ConstructorError(
                None, None, f"duplicate key {key!r} in mapping", key_node.start_mark
            )
        mapping[key] = loader.construct_object(value_node, deep=deep)
    return mapping


StrictLoader.add_constructor(yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG, _no_duplicate_keys)


def load(name):
    return yaml.load((CONTRACTS / name).read_text(encoding="utf-8"), Loader=StrictLoader)


@pytest.fixture(scope="session")
def spec():
    return load("business-spec.yaml")


@pytest.fixture(scope="session")
def architecture():
    return load("architecture.yaml")


@pytest.fixture(scope="session")
def contract():
    return load("openapi.yaml")


# --- generic contract-first guards ------------------------------------------


@pytest.mark.parametrize("name", ["business-spec", "architecture"])
def test_spec_files_match_their_schema(name):
    doc = load(f"{name}.yaml")
    schema = json.loads((CONTRACTS / "schemas" / f"{name}.schema.json").read_text())
    errors = sorted(Draft202012Validator(schema).iter_errors(doc), key=lambda e: list(e.path))
    assert not errors, "\n".join(f"{list(e.path)}: {e.message}" for e in errors)


def test_artifacts_cross_reference_real_paths(spec, architecture):
    for doc in (spec, architecture):
        for ref in doc["meta"].get("related_artifacts", []):
            assert (CONTRACTS / ref).resolve().exists(), f"dangling related_artifact: {ref}"


def test_no_orphan_states(spec, contract):
    """Every job state in the spec exists in the API enum, and vice versa."""
    enum = set(contract["components"]["schemas"]["Job"]["properties"]["status"]["enum"])
    sm = spec["state_machine"]
    used = {t["from"] for t in sm["transitions"]} | {t["to"] for t in sm["transitions"]}
    used |= {sm["initial"], *sm.get("terminal", [])}
    assert used <= enum, f"states missing from the API enum: {sorted(used - enum)}"
    assert enum <= used, f"enum values no transition uses: {sorted(enum - used)}"


def test_transitions_use_declared_actors_and_actions(spec):
    roles = {a["role"]: set(a["can"]) for a in spec["actors"]}
    for t in spec["state_machine"]["transitions"]:
        assert t["role"] in roles, f"{t['action']}: unknown role {t['role']}"
        assert t["action"] in roles[t["role"]], f"{t['role']} cannot {t['action']} per actors"


def test_open_decisions_have_not_been_pre_empted(architecture):
    for adr in architecture["decisions"]:
        if adr["status"] != "open":
            continue
        for target in adr.get("affects", []):
            assert not (REPO / target).exists(), (
                f"{adr['id']} is still open but {target} exists - decide first, code second"
            )


def test_decided_adrs_name_who_decided(architecture):
    for adr in architecture["decisions"]:
        if adr["status"] == "decided":
            assert adr.get("decided_by"), f"{adr['id']}: decided with no decided_by"


def test_blocked_by_points_at_a_real_blocker(architecture):
    ids = {b["id"] for b in architecture["blockers"]}
    for adr in architecture["decisions"]:
        ref = adr.get("blocked_by")
        if ref:
            assert ref in ids, f"{adr['id']}: blocked_by {ref} is not a declared blocker"


def test_ownership_points_at_real_files(architecture):
    files = [row["file"] for row in architecture["ownership"]]
    assert len(files) == len(set(files)), "a file has more than one owner row"
    for f in files:
        assert (REPO / f).exists(), f"ownership: {f} does not exist"


def test_acceptance_criteria_are_covered(spec):
    """Bidirectional once code exists: every non-planned AC has a covers() marker,
    and every marker names a real AC."""
    declared = {ac["id"] for ac in spec["acceptance_criteria"]}
    required = {ac["id"] for ac in spec["acceptance_criteria"] if ac.get("status") != "planned"}
    covered = set()
    # Python guards here, and Rust tests (a `// covers("AC-...")` line above the test fn).
    sources = list((REPO / "tests").rglob("*.py")) + [
        p for p in (REPO / "crates").rglob("*.rs") if "target" not in p.parts]
    for path in sources:
        covered |= set(re.findall(r'covers\(\s*["\'](AC-[A-Z0-9]+-\d+)["\']\s*\)',
                                  path.read_text(encoding="utf-8", errors="replace")))
    assert not required - covered, f"acceptance criteria with no test: {sorted(required - covered)}"
    assert not covered - declared, f"covers() naming unknown criteria: {sorted(covered - declared)}"


def test_planned_operations_are_not_also_routes(contract):
    planned = {(p, m) for p, ops in contract.get("x-planned-operations", {}).items() for m in ops}
    live = {(p, m) for p, ops in (contract.get("paths") or {}).items() for m in ops}
    assert not planned & live, f"operation both planned and live: {sorted(planned & live)}"


# --- project guards ----------------------------------------------------------


def test_principles_name_real_guards(architecture):
    """P-META-01: enforced_by is 'none' or a test that exists."""
    for p in architecture["principles"]:
        ref = p["enforced_by"]
        if ref == "none":
            continue
        file, _, name = ref.partition("::")
        source = (REPO / file).read_text(encoding="utf-8")
        assert re.search(rf"^def {re.escape(name)}\(", source, re.M), f"{p['id']}: {ref} not found"


def test_privilege_matrix_is_closed(spec):
    types = {s["type"] for s in spec["securables"]}
    names = {p["name"] for p in spec["privileges"]}
    for p in spec["privileges"]:
        assert set(p["applies_to"]) <= types, f"{p['name']}: unknown securable {set(p['applies_to']) - types}"
        for key in ("requires", "excludes"):
            unknown = set(p.get(key, [])) - names
            assert not unknown, f"{p['name']}.{key}: unknown privilege {unknown}"
    parents = {s["parent"] for s in spec["securables"]} - {"account"}
    assert parents <= types, f"securable parent not declared: {parents - types}"


AUTHZ = re.compile(r"^(?:(check|filter) (\w+) ([A-Z][A-Z_ ]*?)(?: when external)?|authenticated)$")


def test_every_operation_declares_authz(spec, contract):
    """P-AUTHZ-02: every operation, live or planned, names a check that exists in the
    business-spec (a privilege on a type it applies to, or a workspace-object ACL level)."""
    levels = {o["type"]: set(o["levels"])
              for o in spec.get("workspace_objects", []) + spec.get("admin_scopes", [])}
    grants = {p["name"]: set(p["applies_to"]) for p in spec["privileges"]}
    for section in ("paths", "x-planned-operations"):
        for path, ops in (contract.get(section) or {}).items():
            for method, op in ops.items():
                where = f"{section} {method.upper()} {path}"
                checks = op.get("x-authz")
                assert checks, f"{where}: no x-authz"
                for c in checks:
                    m = AUTHZ.match(c)
                    assert m, f"{where}: bad x-authz {c!r}"
                    if c == "authenticated":
                        continue
                    _, kind, priv = m.groups()
                    if kind in levels:
                        assert priv in levels[kind], f"{where}: {kind} has no ACL level {priv}"
                    elif kind == "any":
                        assert priv in grants, f"{where}: unknown privilege {priv}"
                    else:
                        assert priv in grants, f"{where}: unknown privilege {priv}"
                        assert kind in grants[priv], f"{where}: {priv} does not apply to {kind}"


def test_error_codes_match_the_api(spec, contract):
    codes = set(contract["components"]["schemas"]["ErrorResponse"]["properties"]["error_code"]["enum"])
    used = {e["message"] for e in spec["errors"]}
    assert used == codes, f"spec-only: {sorted(used - codes)}, api-only: {sorted(codes - used)}"


def test_flow_messages_come_from_copy(spec):
    copy = set(spec["copy"].values())
    for name, flow in spec["flows"].items():
        assert flow["user_message"] in copy, f"flow {name}: user_message not in copy"


def test_every_component_is_placed_in_every_mode(spec, architecture):
    """P-DEPLOY-01: every component has a placement for every offering."""
    modes = {o["id"] for o in spec["offerings"]}
    planes = {p["id"] for p in architecture["planes"]}
    for c in architecture["components"]:
        assert c["plane"] in planes, f"{c['id']}: unknown plane {c['plane']}"
        assert set(c["placement"]) == modes, f"{c['id']}: placement {sorted(c['placement'])} != {sorted(modes)}"
        assert set(c["placement"].values()) <= {"ours", "customer"}, f"{c['id']}: bad placement value"


SENSITIVE = {"table data", "query results", "storage credentials", "M2"}


def test_placement_respects_the_boundary(spec, architecture):
    """P-BOUNDARY-01: anything holding data, results, credentials or M2 stays with the customer
    in every offering that promises data never leaves."""
    sealed = [o["id"] for o in spec["offerings"] if o["customer_data_leaves_customer_account"] == "never"]
    for c in architecture["components"]:
        if SENSITIVE & set(c.get("holds", [])):
            for mode in sealed:
                assert c["placement"][mode] == "customer", f"{c['id']} holds sensitive data but runs '{c['placement'][mode]}' in {mode}"


def test_diagrams_exist(architecture):
    for path in architecture["runtime"]["diagrams"]:
        assert (REPO / path).exists(), f"diagram missing: {path}"
        assert (REPO / path).with_suffix(".excalidraw").exists(), f"editable source missing for {path}"


def test_crates_follow_the_layer_rule(architecture):
    """P-LAYER-01: pure layers never import adapters or framework crates."""
    rule = architecture["code_structure"]
    for crate in sorted((REPO / "crates").glob("*/")):
        for layer in rule["pure_layers"]:
            for path in sorted((crate / layer).rglob("*.rs")):
                text = path.read_text(encoding="utf-8")
                code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
                # A crate is imported when its path is used (`use x`, `x::`); a mere
                # word such as an engine name in a string is not an import.
                hits = [name for name in rule["forbidden_in_pure_layers"]
                        if re.search(rf"(\buse\s+{re.escape(name.replace('-', '_'))}\b|\b{re.escape(name.replace('-', '_'))}::)", code)]
                assert not hits, f"{path.relative_to(REPO)} imports {hits} (P-LAYER-01)"


HEX = re.compile(r"#[0-9A-Fa-f]{6}\b|#[0-9A-Fa-f]{3}\b")


def test_web_uses_only_palette_colors(architecture):
    """P-UI-01: once the web app exists, every hex color in it is a palette token."""
    ui = architecture["ui"]
    assert set(ui["roles"]["neutral"] + ui["roles"]["accent"] + ui["roles"]["error"] + ui["roles"].get("object", []) + ui["roles"].get("chart", [])) == set(ui["palette"])
    allowed = {v.lower() for v in ui["palette"].values()}
    roots = [root for root in ui["web_roots"] if (REPO / root).exists()]
    if not roots:
        return
    # Source files only: tracked or new-but-not-ignored. Build output (dist/, generated
    # pages, copied diagrams, node_modules) is gitignored and not ours to police.
    listed = subprocess.run(["git", "ls-files", "--cached", "--others", "--exclude-standard", "--", *roots],
                            cwd=REPO, capture_output=True, text=True, check=True).stdout.split()
    for path in (REPO / name for name in sorted(listed)):
        if path.suffix not in {".css", ".scss", ".ts", ".tsx", ".svg", ".html", ".astro"} or not path.exists():
            continue
        for color in HEX.findall(path.read_text(encoding="utf-8", errors="replace")):
            assert color.lower() in allowed, f"{path.relative_to(REPO)}: {color} is not in ui.palette (P-UI-01)"


def test_docs_reference_pages_are_generated(architecture):
    """P-DOCS-01: generated reference pages come from real contracts, are gitignored,
    and are never committed by hand."""
    site = architecture["docs_site"]
    for g in site["generated"]:
        source = g["from"].split("#")[0]
        assert (REPO / source).exists(), f"{g['page']}: source {source} missing"
    if not (REPO / site["root"]).exists():
        return
    assert (REPO / site["generator"]).exists(), f"generator missing: {site['generator']}"
    gitignore = (REPO / ".gitignore").read_text(encoding="utf-8")
    assert site["generated_dir"] in gitignore, f"{site['generated_dir']} must be gitignored"
    tracked = subprocess.run(["git", "ls-files", site["generated_dir"]], cwd=REPO,
                             capture_output=True, text=True, check=True).stdout.strip()
    assert not tracked, f"generated reference pages are committed: {tracked.splitlines()[:3]}"


def test_rust_style_limits_match_the_contract(architecture):
    """P-LAYER-01 (style): clippy.toml and [workspace.lints] carry exactly the contract's limits,
    and every crate opts into the workspace lints, so `clippy -D warnings` enforces them."""
    style = architecture["code_structure"]["style"]
    if not (REPO / "Cargo.toml").exists():
        return
    clippy = (REPO / "clippy.toml").read_text(encoding="utf-8")
    for key, value in style["limits"].items():
        assert re.search(rf"^{re.escape(key)}\s*=\s*{value}\s*$", clippy, re.M), f"clippy.toml: {key} != {value}"
    cargo = (REPO / "Cargo.toml").read_text(encoding="utf-8")
    for table, lints in style["lints"].items():
        section = re.search(rf"^\[workspace\.lints\.{table}\]\n(.*?)(?=^\[|\Z)", cargo, re.M | re.S)
        assert section, f"Cargo.toml: no [workspace.lints.{table}]"
        for lint, level in lints.items():
            assert re.search(rf'^{lint}\s*=\s*"{level}"', section.group(1), re.M), f"Cargo.toml: {table}::{lint} != {level}"
    for manifest in sorted((REPO / "crates").glob("*/Cargo.toml")):
        assert re.search(r"^\[lints\]\nworkspace = true", manifest.read_text(encoding="utf-8"), re.M), \
            f"{manifest.relative_to(REPO)} does not opt into [workspace.lints]"


# Bodies that must never be kept in an audit event: SQL, Iceberg metadata,
# serving queries, policy resolution (business-spec audit.never_records).
NEVER_AUDIT_BODY = {"submitJob", "icebergCreateTable", "icebergCommitTable", "icebergCommitTransaction",
                    "runServingQuery", "resolvePolicies"}


def test_audited_request_bodies_are_governance_changes(contract):
    """P-AUDIT-01: only state-changing operations keep their request body in the audit log,
    and none of them carries SQL, Iceberg metadata or a serving query."""
    marked = []
    for section in ("paths", "x-planned-operations"):
        for path, ops in (contract.get(section) or {}).items():
            for method, op in ops.items():
                if not op.get("x-audit-request-body"):
                    continue
                marked.append(op["operationId"])
                assert method in {"post", "put", "patch"}, f"{op['operationId']}: {method} has no body to audit"
                assert op["operationId"] not in NEVER_AUDIT_BODY, f"{op['operationId']}: its body must not be audited"
                assert "requestBody" in op, f"{op['operationId']}: marked but has no requestBody"
    assert marked, "no operation keeps its request body - the audit log would miss every governance change"


def test_shared_crates_stay_pure(architecture):
    """code_structure.modules: kernel and catalog depend on no framework or adapter crate,
    and nothing they depend on is a context crate that depends back on them."""
    rule = architecture["code_structure"]
    modules = {m["crate"]: m for m in rule.get("modules", [])}
    for crate, module in modules.items():
        manifest = REPO / crate / "Cargo.toml"
        if not manifest.exists() or crate == "crates/metastore":
            continue
        deps = re.search(r"^\[dependencies\]\n(.*?)(?=^\[|\Z)", manifest.read_text(encoding="utf-8"), re.M | re.S)
        names = set(re.findall(r"^([A-Za-z0-9_-]+)\s*=", deps.group(1), re.M)) if deps else set()
        forbidden = {n.split("::")[-1].replace("_", "-") for n in rule["forbidden_in_pure_layers"]} | {"lake-metastore"}
        hits = sorted(names & forbidden)
        assert not hits, f"{crate} depends on {hits} (code_structure.modules)"
        allowed = {f"lake-{Path(d).name}" for d in module["depends_on"]}
        internal = {n for n in names if n.startswith("lake-")}
        assert internal <= allowed, f"{crate} depends on {sorted(internal - allowed)} beyond {module['depends_on']}"


def test_ui_zones_cover_every_console(architecture):
    """web_app.zones: exactly three zones (platform control plane, control plane, data plane),
    each on a declared plane, and every console sits in at least one zone."""
    web = architecture["web_app"]
    zones = web["zones"]
    assert [z["id"] for z in zones] == ["platform_control_plane", "control_plane", "data_plane"]
    planes = {p["id"] for p in architecture["planes"]}
    for z in zones:
        assert z["plane"] in planes, f"zone {z['id']}: unknown plane {z['plane']}"
    consoles = {c["id"] for c in web["consoles"]}
    zoned = {c for z in zones for c in z["consoles"]}
    assert zoned <= consoles, f"zones name unknown consoles {sorted(zoned - consoles)}"
    assert consoles <= zoned, f"consoles in no zone {sorted(consoles - zoned)}"
