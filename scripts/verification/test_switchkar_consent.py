"""Run with python3 -m unittest scripts.verification.test_switchkar_consent."""
from unittest import TestCase
from unittest.mock import Mock, call, patch

from crates.careers.tests.engine.engine import Walk


class DirectConsent(TestCase):
    def test_waits_for_a_later_millisecond_before_recording_the_only_reply(self):
        walk = Mock(spec=Walk)
        target = dict(sequence_id="sequence", step=1, fingerprint="draft")
        walk.ok.side_effect = [dict(id="question", code="abc"), dict(id="reply"), SystemExit("refused")]
        # The question returns at 42. The clock stays there across two polls.
        walk.now.side_effect = [42, 42, 42, 43]
        with patch("time.sleep"), self.assertRaisesRegex(SystemExit, "refused"):
            Walk.approve_direct(walk, "candidate", **target)

        self.assertEqual(walk.method_calls, [
            call.ok("careers.approach_question", **target, direct=True),
            call.now(), call.now(), call.now(), call.now(),
            call.ok("careers.statement_add", candidate_id="candidate", kind="chat", text="Yes abc"),
            call.ok("careers.approach_approve", **target, question_id="question",
                    statement_id="reply", quote="Yes abc"),
        ])

    def test_stalled_clock_stops_before_recording_consent(self):
        walk = Mock(spec=Walk)
        walk.ok.return_value = dict(id="question", code="abc")
        walk.now.return_value = 42
        with patch("time.monotonic", side_effect=[0, 2]), self.assertRaisesRegex(SystemExit, "clock"):
            Walk.approve_direct(walk, "candidate", sequence_id="sequence", fingerprint="draft")
        walk.ok.assert_called_once_with("careers.approach_question", sequence_id="sequence",
                                        fingerprint="draft", direct=True)
