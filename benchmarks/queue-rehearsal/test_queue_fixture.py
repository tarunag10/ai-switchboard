import unittest
from queue_fixture import Gate

class FixtureTests(unittest.TestCase):
    def setUp(self):
        self.g = Gate(2)

    def add(self, *pairs):
        for job, repo in pairs:
            self.g.put(job, repo)

    def test_only_two_claims(self):
        self.add(("a","one"),("b","two"),("c","three"))
        self.assertEqual(self.g.claim(), ["a","b"])
        self.assertEqual(self.g.claim(), [])
        self.assertEqual(self.g.snapshot()["c"], "capacity")

    def test_older_same_repo_waits_other_repo_can_run(self):
        self.add(("a","one"),("b","one"),("c","two"))
        self.assertEqual(self.g.claim(), ["a","c"])
        self.assertEqual(self.g.snapshot()["b"], "repo_busy")
        self.g.finish("a")
        self.assertEqual(self.g.claim(), ["b"])

    def test_active_cancel_does_not_release(self):
        self.add(("a","one"),("b","one"),("c","two"),("d","three"))
        self.g.claim()
        self.g.cancel("a")
        self.assertEqual(self.g.snapshot()["a"], "cancel_requested")
        self.assertEqual(self.g.claim(), [])
        self.g.confirm_stopped("a")
        self.assertEqual(self.g.claim(), ["b"])

    def test_pending_cancel_never_claimed(self):
        self.add(("a","one"),("b","one"))
        self.g.cancel("a")
        self.assertEqual(self.g.claim(), ["b"])

    def test_unknown_is_not_retried_or_freed(self):
        self.add(("a","one"),("b","two"),("c","one"),("d","three"))
        self.g.claim()
        self.g.lose_contact("a")
        self.assertEqual(self.g.snapshot()["a"], "unconfirmed_stop")
        self.assertEqual(self.g.claim(), [])
        with self.assertRaises(ValueError): self.g.finish("a")
        self.g.confirm_stopped("a")
        self.assertEqual(self.g.claim(), ["c"])

    def test_duplicate_rejected_even_after_completion(self):
        self.add(("a","one"))
        self.g.claim()
        self.g.finish("a")
        with self.assertRaises(ValueError): self.g.put("a","one")

    def test_pause_is_not_cancel(self):
        self.add(("a","one"),("b","two"),("c","three"))
        self.g.claim()
        self.g.paused = True
        self.g.finish("a")
        self.assertEqual(self.g.claim(), [])
        self.assertEqual(self.g.snapshot()["c"], "paused")
        self.g.paused = False
        self.assertEqual(self.g.claim(), ["c"])

    def test_review_is_not_automatic_release(self):
        self.add(("a","one"))
        self.g.claim()
        self.g.finish("a")
        self.assertEqual(self.g.snapshot()["a"], "awaiting_review")
        self.g.review("a", accepted=True)
        self.assertEqual(self.g.snapshot()["a"], "reviewed")
        with self.assertRaises(ValueError): self.g.review("a", accepted=True)

    def test_reject_review_records_outcome(self):
        self.add(("a","one"))
        self.g.claim()
        self.g.finish("a")
        self.g.review("a", accepted=False)
        self.assertEqual(self.g.snapshot()["a"], "rejected")

    def test_illegal_transition_cannot_free_slot(self):
        self.add(("a","one"),("b","two"),("c","three"))
        self.g.claim()
        for f in (lambda:self.g.confirm_stopped("a"),lambda:self.g.review("a",accepted=True)):
            with self.assertRaises(ValueError): f()
        self.assertEqual(self.g.claim(), [])

    def test_exhaustive_small_queue_repo_assignments(self):
        from itertools import product
        for repos in product(("one","two","three"), repeat=4):
            g = Gate(2)
            for job, repo in zip("abcd", repos): g.put(job,repo)
            done = set()
            while len(done) < 4:
                started = g.claim()
                self.assertTrue(started)
                self.assertLessEqual(len(started),2)
                self.assertEqual(len({repos["abcd".index(j)] for j in started}),len(started))
                self.assertFalse(done.intersection(started))
                for j in started:
                    g.finish(j)
                    self.assertEqual(g.snapshot()[j], "awaiting_review")
                done.update(started)
