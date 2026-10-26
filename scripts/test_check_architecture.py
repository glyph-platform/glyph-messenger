"""Regression cases for architecture policy, independent of Cargo/network."""

from contextlib import redirect_stderr
import io
import json
import unittest
from unittest.mock import patch

from check_architecture import check_metadata, main


def fixture(extra_edges=None, extra_workspace=()):
    edges = {
        "glyph-messenger": ["glyph-core"],
        "glyph-core": ["glyph-domain", "glyph-store"],
        "glyph-domain": [],
        "glyph-store": ["redb"],
        "redb": [],
    }
    edges.update(extra_edges or {})
    workspace = {"glyph-messenger", "glyph-core", "glyph-domain", "glyph-store", *extra_workspace}
    # IDs deliberately differ from names, as they do in actual Cargo metadata.
    package_id = lambda name: f"path+file:///fixture/{name}#0.1.0"
    return {
        "packages": [{"id": package_id(name), "name": name} for name in edges],
        "workspace_members": [package_id(name) for name in sorted(workspace)],
        "resolve": {
            "nodes": [
                {
                    "id": package_id(name),
                    "dependencies": [package_id(dependency) for dependency in dependencies],
                    "deps": [
                        {"name": "renamed_alias", "pkg": package_id(dependency)}
                        for dependency in dependencies
                    ],
                }
                for name, dependencies in edges.items()
            ],
        },
    }


class ArchitectureTests(unittest.TestCase):
    def test_adapter_can_depend_on_storage(self):
        self.assertEqual(check_metadata(fixture()), [])

    def test_domain_cannot_depend_on_infrastructure_through_a_renamed_wrapper(self):
        errors = check_metadata(fixture({"glyph-domain": ["wrapper"], "wrapper": ["redb"]}))
        self.assertIn("Domain depends on infrastructure: glyph-domain -> wrapper -> redb", errors)

    def test_all_gpui_and_iroh_variants_are_forbidden(self):
        for dependency in ["gpui", "gpui-fast", "gpui-base", "iroh", "iroh-base", "iroh-p2p-core", "lawn-ui"]:
            with self.subTest(dependency=dependency):
                errors = check_metadata(fixture({"glyph-domain": [dependency], dependency: []}))
                self.assertTrue(any("Domain depends on infrastructure" in error for error in errors))

    def test_wire_protocol_cannot_leak_back_into_domain(self):
        errors = check_metadata(fixture({"glyph-domain": ["glyph-protocol"], "glyph-protocol": []}))
        self.assertTrue(any("glyph-domain -> glyph-protocol" in error for error in errors))

    def test_domain_may_use_pure_external_library(self):
        self.assertEqual(check_metadata(fixture({"glyph-domain": ["serde"], "serde": []})), [])

    def test_ui_storage_edge_is_rejected_but_transitive_adapter_storage_is_allowed(self):
        for dependency in ["glyph-store", "redb"]:
            with self.subTest(dependency=dependency):
                errors = check_metadata(fixture({"glyph-messenger": ["glyph-core", dependency]}))
                self.assertTrue(any("UI depends directly on storage" in error for error in errors))

    def test_workspace_cycle_is_reported_with_path(self):
        errors = check_metadata(fixture({"glyph-store": ["glyph-core"]}))
        self.assertTrue(any("glyph-core -> glyph-store -> glyph-core" in error for error in errors))

    def test_disconnected_workspace_cycle_is_detected(self):
        errors = check_metadata(fixture({"a": ["b"], "b": ["a"]}, ["a", "b"]))
        self.assertIn("Workspace dependency cycle: a -> b -> a", errors)

    def test_external_dev_cycle_does_not_fail_workspace_policy(self):
        self.assertEqual(check_metadata(fixture({"external-a": ["external-b"], "external-b": ["external-a"]})), [])

    def test_domain_graph_traversal_terminates_with_a_cycle(self):
        errors = check_metadata(fixture({"glyph-domain": ["helper"], "helper": ["glyph-domain", "redb"]}))
        self.assertTrue(any("glyph-domain -> helper -> redb" in error for error in errors))

    def test_missing_domain_fails_instead_of_silently_skipping_policy(self):
        metadata = fixture()
        metadata["workspace_members"] = [
            package for package in metadata["workspace_members"] if "glyph-domain" not in package
        ]
        self.assertTrue(any("glyph-domain" in error for error in check_metadata(metadata)))

    def test_no_deps_metadata_is_rejected(self):
        metadata = fixture()
        metadata["resolve"] = None
        self.assertEqual(check_metadata(metadata), ["Cargo metadata has no resolved graph; do not use --no-deps."])

    def test_missing_resolve_is_rejected(self):
        metadata = fixture()
        del metadata["resolve"]
        self.assertEqual(check_metadata(metadata), ["Cargo metadata has no resolved graph; do not use --no-deps."])

    def test_empty_resolved_graph_is_rejected(self):
        metadata = fixture()
        metadata["resolve"]["nodes"] = []
        self.assertEqual(check_metadata(metadata), ["Cargo metadata is missing workspace packages or dependency nodes."])

    def test_missing_workspace_node_is_rejected(self):
        metadata = fixture()
        metadata["resolve"]["nodes"] = [
            node for node in metadata["resolve"]["nodes"] if "glyph-domain" not in node["id"]
        ]
        self.assertEqual(check_metadata(metadata), ["Cargo metadata is missing workspace packages or dependency nodes."])

    def test_dependency_without_package_record_is_rejected(self):
        metadata = fixture()
        metadata["packages"] = [package for package in metadata["packages"] if package["name"] != "redb"]
        self.assertEqual(check_metadata(metadata), ["Cargo metadata has unresolved dependency edges."])

    def test_incomplete_graph_is_rejected(self):
        metadata = fixture()
        metadata["resolve"]["nodes"].pop()
        self.assertEqual(check_metadata(metadata), ["Cargo metadata has unresolved dependency edges."])

    def test_command_returns_failure_for_invalid_json_and_schema(self):
        for contents in ["not-json", json.dumps({"packages": []}), json.dumps([])]:
            with self.subTest(contents=contents):
                with patch("sys.argv", ["check_architecture", "--metadata", "metadata.json"]):
                    with patch("check_architecture.Path.read_text", return_value=contents):
                        with redirect_stderr(io.StringIO()):
                            self.assertEqual(main(), 1)


if __name__ == "__main__":
    unittest.main()
