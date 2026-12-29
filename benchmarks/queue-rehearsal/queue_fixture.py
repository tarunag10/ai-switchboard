"""Stand-alone, synthetic scheduler exercise. Does not start or stop anything."""
from dataclasses import dataclass

HOLD = frozenset(("running", "cancel_requested", "unconfirmed_stop"))

@dataclass
class _Row:
    repo: str
    state: str = "queued"

class Gate:
    def __init__(self, capacity):
        if type(capacity) is not int or not 1 <= capacity <= 2:
            raise ValueError("fixture capacity must be one or two")
        self._capacity = capacity
        self.paused = False
        self._rows = {}

    def put(self, job, repo):
        if not isinstance(job, str) or not job.strip() or not isinstance(repo, str) or not repo.strip():
            raise ValueError("job and repo must be non-empty labels")
        if job in self._rows:
            raise ValueError("job already exists")
        self._rows[job] = _Row(repo)

    def _blocking(self, row, repos, count):
        if self.paused:
            return "paused"
        if row.repo in repos:
            return "repo_busy"
        if count >= self._capacity:
            return "capacity"
        return "ready"

    def _held(self):
        held = [row for row in self._rows.values() if row.state in HOLD]
        return {r.repo for r in held}, len(held)

    def claim(self):
        """Simulate starting the oldest eligible rows, allowing other repos through."""
        repos, count = self._held()
        started = []
        for job, row in self._rows.items():
            if row.state != "queued" or self._blocking(row, repos, count) != "ready":
                continue
            row.state = "running"
            repos.add(row.repo)
            count += 1
            started.append(job)
        return started

    def snapshot(self):
        repos, count = self._held()
        return {job: self._blocking(row, repos, count) if row.state == "queued" else row.state
                for job, row in self._rows.items()}

    def _move(self, job, allowed, new):
        row = self._rows.get(job)
        if row is None or row.state not in allowed:
            raise ValueError("transition refused")
        row.state = new

    def cancel(self, job):
        row = self._rows.get(job)
        if row is not None and row.state == "queued":
            self._move(job, {"queued"}, "cancelled")
        else:
            self._move(job, {"running"}, "cancel_requested")

    def lose_contact(self, job):
        self._move(job, {"running","cancel_requested"}, "unconfirmed_stop")

    def confirm_stopped(self, job):
        """Inject a fictional trusted stop receipt; no actual process inspection."""
        self._move(job, {"cancel_requested","unconfirmed_stop"}, "stopped")

    def finish(self, job):
        self._move(job, {"running"}, "awaiting_review")

    def review(self, job, *, accepted):
        if type(accepted) is not bool:
            raise ValueError("expected an explicit decision")
        self._move(job, {"awaiting_review"}, "reviewed" if accepted else "rejected")

def demo():
    g = Gate(2)
    for pair in [("draft summary","sample-a"),("format summary","sample-a"),
                 ("index notes","sample-b"),("make reading list","sample-c")]:
        g.put(*pair)
    def show(label):
        print(label, g.snapshot())
    print("Claim", g.claim())
    show("Two active, same-repo wait and capacity wait")
    g.cancel("draft summary")
    g.lose_contact("draft summary")
    show("Requested cancellation, stop unconfirmed")
    print("Claim", g.claim())
    g.finish("index notes")
    print("Claim", g.claim())
    show("Only the confirmed slot was freed")
    g.confirm_stopped("draft summary")
    print("Claim", g.claim())
    show("Confirmed stop released its repo lock")

if __name__ == "__main__":
    demo()
