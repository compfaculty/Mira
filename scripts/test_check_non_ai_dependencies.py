import importlib.util
from io import StringIO
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("checker", "scripts/check_non_ai_dependencies.py")
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)


class ProfileTests(unittest.TestCase):
    @patch.object(checker.subprocess, "run")
    def test_reference_graphs_are_enforced(self, run):
        for feature in ("surrealdb", "totp"):
            with self.subTest(feature=feature):
                def cargo(command, **kwargs):
                    output = "mira v0.1.0\n"
                    if f"mira-reference-app/{feature}" in command:
                        self.assertIn("--locked", command)
                        self.assertIn("normal,build", command)
                        output += "rap-client v0.2.0\n"
                    return checker.subprocess.CompletedProcess(command, 0, output)

                run.side_effect = cargo
                with (
                    patch("sys.stdout", new_callable=StringIO),
                    patch("sys.stderr", new_callable=StringIO) as errors,
                ):
                    self.assertEqual(checker.main(), 1)
                    self.assertIn("rap-client", errors.getvalue())


class GraphParserTests(unittest.TestCase):
    def test_direct_and_transitive_prohibited(self):
        self.assertEqual(checker.prohibited_names("mira v0.1.0\nrap-client v0.2.0\ninfinity-agent-core v1.0.0"),
                         {"rap-client", "infinity-agent-core"})

    def test_mixed_edge_graph_is_read_as_one_graph(self):
        self.assertEqual(checker.prohibited_names("mira v0.1.0\nserde v1.0.0\nrap-protocol v0.2.0"),
                         {"rap-protocol"})

    def test_allowed_and_duplicate_nodes(self):
        self.assertEqual(checker.prohibited_names("mira v0.1.0\nserde v1.0.0\nserde v1.0.0"), set())

    def test_prohibited_names(self):
        for name in checker.PROHIBITED:
            with self.subTest(name=name):
                self.assertEqual(checker.prohibited_names(f"{name} v1.0.0"), {name})

    def test_empty_and_malformed_fail_closed(self):
        for output in ("", "  \n\t", "not a cargo row"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                checker.prohibited_names(output)


if __name__ == "__main__":
    unittest.main()
