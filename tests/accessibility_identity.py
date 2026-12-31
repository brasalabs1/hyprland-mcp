"""Pure regression tests for stale index guards; no GUI or DBus required."""
import runpy
import unittest
from pathlib import Path

bridge = runpy.run_path(str(Path(__file__).resolve().parents[1] / "src/accessibility/bridge.py"))
fingerprint = bridge["fingerprint"]
require_same = bridge["require_same"]
require_unique_index = bridge["require_unique_index"]
BridgeError = bridge["BridgeError"]
interaction_allowed = bridge["interaction_allowed"]
require_exact_window = bridge["require_exact_window"]


class IndexIdentityTests(unittest.TestCase):
    def test_missing_accessibility_app_distinct_from_window_identity(self):
        for apps, windows, code in [(0, 0, "unsupported"), (1, 0, "not_found"),
                                    (1, 2, "ambiguous"), (2, 1, "ambiguous")]:
            with self.subTest(apps=apps, windows=windows):
                with self.assertRaises(BridgeError) as caught:
                    require_exact_window(apps, windows)
                self.assertEqual(caught.exception.code, code)
        require_exact_window(1, 1)

    def test_reordered_actions_rejected(self):
        original = [fingerprint("activate"), fingerprint("dismiss")]
        with self.assertRaises(BridgeError) as caught:
            require_same(original, original[::-1], "stale")
        self.assertEqual(caught.exception.code, "stale")

    def test_reordered_selection_children_rejected(self):
        original = [fingerprint(["/tab1", "tab", "", "One"]),
                    fingerprint(["/tab2", "tab", "", "Two"])]
        with self.assertRaises(BridgeError) as caught:
            require_same(original, original[::-1], "stale")
        self.assertEqual(caught.exception.code, "stale")

    def test_reused_path_with_new_child_rejected(self):
        with self.assertRaises(BridgeError):
            require_same(fingerprint(["/tab1", "tab", "", "One"]),
                         fingerprint(["/tab1", "tab", "", "Other"]), "stale")

    def test_duplicate_actions_rejected(self):
        action = fingerprint("activate")
        with self.assertRaises(BridgeError) as caught:
            require_unique_index([action, action], 0, "ambiguous")
        self.assertEqual(caught.exception.code, "ambiguous")

    def test_sensitive_or_missing_child_rejected(self):
        with self.assertRaises(BridgeError) as caught:
            require_unique_index([None], 0, "missing")
        self.assertEqual(caught.exception.code, "permission_denied")

    def test_sensitive_state_required_for_action(self):
        self.assertTrue(interaction_allowed(False, True, True))
        self.assertFalse(interaction_allowed(False, False, True))
        self.assertFalse(interaction_allowed(True, True, True))
        self.assertFalse(interaction_allowed(False, True, False))

    def test_unchanged_selection_accepted(self):
        children = [fingerprint("first"), fingerprint("second")]
        require_same(children, list(children), "stale")
        require_unique_index(children, 1, "ambiguous")


if __name__ == "__main__":
    unittest.main()
