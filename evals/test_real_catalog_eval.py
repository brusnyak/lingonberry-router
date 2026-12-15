import contextlib
import io
import subprocess
import unittest
from unittest.mock import patch

import real_catalog_eval as evaluator


class RealCatalogEvalTests(unittest.TestCase):
    def response(self, stdout='{"hits": []}', returncode=0):
        return subprocess.CompletedProcess([], returncode, stdout, "")

    def test_valid_hits_and_abstention(self):
        for stdout, expected in [(' {"hits": []} ', []), ('{"hits": [{"name": "review"}]}', ["review"])]:
            with self.subTest(stdout=stdout), patch.object(evaluator.subprocess, "run", return_value=self.response(stdout)):
                self.assertEqual(evaluator.brief_hits("lb", "query", {}), expected)

    def test_cli_errors_are_not_abstentions(self):
        failures = [subprocess.TimeoutExpired("lb", 60), FileNotFoundError("lb"), UnicodeDecodeError("utf8", b"\xff", 0, 1, "invalid")]
        for failure in failures:
            with self.subTest(failure=failure), patch.object(evaluator.subprocess, "run", side_effect=failure):
                with self.assertRaises(evaluator.BriefError):
                    evaluator.brief_hits("lb", "query", {})
        with patch.object(evaluator.subprocess, "run", return_value=self.response(returncode=1)):
            with self.assertRaisesRegex(evaluator.BriefError, "CLI exit 1"):
                evaluator.brief_hits("lb", "query", {})

    def test_invalid_json_and_schema_are_errors(self):
        for stdout in ["", "oops", "null", "[]", "{}", '{"hits": null}', '{"hits": {}}', '{"hits": [null]}', '{"hits": [{}]}', '{"hits": [{"name": 3}]}', '{"hits": [{"name": " "}]}']:
            with self.subTest(stdout=stdout), patch.object(evaluator.subprocess, "run", return_value=self.response(stdout)):
                with self.assertRaises(evaluator.BriefError):
                    evaluator.brief_hits("lb", "query", {})

    def run_eval(self, cases, outcomes, release=False):
        output = io.StringIO()
        with patch.object(evaluator, "brief_hits", side_effect=outcomes), contextlib.redirect_stdout(output):
            code = evaluator.evaluate(cases, binary="lb", release=release)
        return code, output.getvalue()

    def test_negative_error_fails_otherwise_passing_gate(self):
        cases = [{"q": "positive", "ok": ["review"]}, {"q": "negative", "ok": []}]
        code, output = self.run_eval(cases, [["review"], evaluator.BriefError("timeout")])
        self.assertEqual(code, 1)
        self.assertIn("evaluation errors 1", output)
        self.assertIn("error ('negative', 'timeout')", output)
        self.assertNotIn("miss ", output)

    def test_positive_error_stays_in_denominator_and_does_not_stop_batch(self):
        cases = [{"q": "broken", "ok": ["review"]}, {"q": "valid", "ok": ["review"]}]
        code, output = self.run_eval(cases, [evaluator.BriefError("CLI exit 1"), ["review"]])
        self.assertEqual(code, 1)
        self.assertIn("positives 2: top1 1 top3 1 (50%)", output)
        self.assertNotIn("miss ", output)

    def test_report_only_holdout_error_still_fails_gate(self):
        cases = [{"q": "positive", "ok": ["review"]}, {"q": "held", "ok": ["review"], "holdout": True}]
        code, _ = self.run_eval(cases, [["review"], evaluator.BriefError("invalid JSON")])
        self.assertEqual(code, 1)

    def test_success_and_release_holdout_gate(self):
        cases = [{"q": "positive", "ok": ["review"]}, {"q": "negative", "ok": []}, {"q": "held", "ok": ["review"], "holdout": True}]
        for release, holdout_hits, expected in [(False, [], 0), (True, [], 1), (True, ["review"], 0)]:
            with self.subTest(release=release, holdout_hits=holdout_hits):
                code, _ = self.run_eval(cases, [["review"], [], holdout_hits], release)
                self.assertEqual(code, expected)

    def test_empty_cases_fail_cleanly(self):
        code, _ = self.run_eval([], [])
        self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main()
