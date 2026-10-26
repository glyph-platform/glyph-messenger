#!/usr/bin/env python3
"""Check resolved Cargo dependency boundaries without building native adapters.

Uses the complete, all-features Cargo graph, including target-specific, build,
and workspace dev dependencies. Package IDs (not dependency aliases) identify
edges, so renamed dependencies cannot bypass a boundary.
"""

from __future__ import annotations

import argparse
from collections import deque
import json
from pathlib import Path
import subprocess
import sys


DOMAIN_PACKAGES = {"glyph-domain"}
DOMAIN_FORBIDDEN = {
    "glyph-messenger",
    "glyph-core",
    "glyph-crypto",
    "glyph-media",
    "glyph-net",
    "glyph-protocol",
    "glyph-server",
    "glyph-store",
    "glyph-sync",
    "lawn-ui",
    "redb",
}


def forbidden_in_domain(name: str) -> bool:
    return (
        name in DOMAIN_FORBIDDEN
        or name == "gpui"
        or name.startswith("gpui-")
        or name == "iroh"
        or name.startswith("iroh-")
    )


def find_cycle(graph: dict[str, set[str]]) -> list[str] | None:
    """Return one actionable cycle in the workspace graph, if present."""
    visited: set[str] = set()
    active: list[str] = []
    active_positions: dict[str, int] = {}

    def visit(node: str) -> list[str] | None:
        if node in active_positions:
            return active[active_positions[node] :] + [node]
        if node in visited:
            return None
        active_positions[node] = len(active)
        active.append(node)
        for dependency in sorted(graph[node]):
            if cycle := visit(dependency):
                return cycle
        active.pop()
        del active_positions[node]
        visited.add(node)
        return None

    for node in sorted(graph):
        if cycle := visit(node):
            return cycle
    return None


def check_metadata(metadata: dict) -> list[str]:
    """Return violations; malformed/incomplete metadata must fail closed."""
    packages = {package["id"]: package["name"] for package in metadata["packages"]}
    workspace = set(metadata["workspace_members"])
    if not metadata.get("resolve"):
        return ["Cargo metadata has no resolved graph; do not use --no-deps."]
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    if not workspace <= packages.keys() or not workspace <= nodes.keys():
        return ["Cargo metadata is missing workspace packages or dependency nodes."]
    graph = {node_id: set(node["dependencies"]) for node_id, node in nodes.items()}
    all_edges = set().union(*graph.values()) if graph else set()
    if not graph.keys() <= packages.keys() or not all_edges <= graph.keys():
        return ["Cargo metadata has unresolved dependency edges."]

    errors = []
    workspace_names = {packages[package_id] for package_id in workspace}
    for required in sorted(DOMAIN_PACKAGES | {"glyph-messenger", "glyph-core"}):
        if required not in workspace_names:
            errors.append(f"Required architecture package is absent from workspace: {required}")

    workspace_graph = {
        package_id: dependencies & workspace
        for package_id, dependencies in graph.items()
        if package_id in workspace
    }
    if cycle := find_cycle(workspace_graph):
        errors.append("Workspace dependency cycle: " + " -> ".join(packages[node] for node in cycle))

    for root in sorted(workspace):
        name = packages[root]
        if name in DOMAIN_PACKAGES:
            queue = deque([(root, [name])])
            visited = {root}
            while queue:
                node, path = queue.popleft()
                for dependency in sorted(graph[node]):
                    if dependency in visited:
                        continue
                    visited.add(dependency)
                    dependency_name = packages[dependency]
                    dependency_path = path + [dependency_name]
                    if forbidden_in_domain(dependency_name):
                        errors.append("Domain depends on infrastructure: " + " -> ".join(dependency_path))
                    else:
                        queue.append((dependency, dependency_path))
        if name == "glyph-messenger":
            for dependency in sorted(graph[root]):
                if packages[dependency] in {"glyph-store", "redb"}:
                    errors.append(
                        f"UI depends directly on storage: glyph-messenger -> {packages[dependency]}; "
                        "use the glyph-core application ports."
                    )
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--metadata", type=Path, help="Read an existing cargo metadata JSON file")
    parser.add_argument("--offline", action="store_true", help="Resolve using Cargo's local cache")
    args = parser.parse_args()
    try:
        if args.metadata:
            metadata = json.loads(args.metadata.read_text(encoding="utf-8-sig"))
        else:
            command = ["cargo", "metadata", "--format-version", "1", "--locked", "--all-features"]
            if args.offline:
                command.append("--offline")
            result = subprocess.run(
                command,
                cwd=Path(__file__).resolve().parents[1],
                check=True,
                stdout=subprocess.PIPE,
                encoding="utf-8",
            )
            metadata = json.loads(result.stdout)
        errors = check_metadata(metadata)
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError, TypeError) as error:
        print(f"Architecture check could not run: {error}", file=sys.stderr)
        return 1
    if errors:
        for error in errors:
            print(error, file=sys.stderr)
        return 1
    print("Architecture checks passed: acyclic workspace, pure domain, no direct UI storage dependency.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
