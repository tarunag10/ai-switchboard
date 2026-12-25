# Provider-neutral queue policy rehearsal

This offline reference fixture supports the Agent Control Center design. It models a bounded worker queue with fictional jobs and repository labels, not an operational scheduler or evidence of a provider concurrency limit. A test limit of two is deliberately small to expose competing states.

From the repository root (Python 3.9+, standard library only):

```sh
python3 benchmarks/queue-rehearsal/queue_fixture.py
python3 -m unittest discover -s benchmarks/queue-rehearsal -v
```

The controller starts the oldest eligible tasks, skipping a busy repository without blocking unrelated tasks. Pausing prevents new starts. Cancellation requests and loss of contact retain both slot and repository lock until a simulated stop confirmation; finishing opens the slot and leaves the result awaiting explicit review. A reviewed result does not trigger any writes, deployment or publication.

Tests cover 81 assignments of four jobs to three repository labels, capacity, same-repository exclusion, duplicate jobs, pause, cancellation, uncertain stops, and review transitions. The fixture is single-threaded and in memory. It does not establish crash recovery, transactional claims, canonical worktree identity, real worker cancellation, verified process receipts, or production integration.

A future durable controller should allocate slots and canonical repository locks atomically with unique attempt IDs. On restart, treat stale claims as uncertain rather than freeing them without evidence. Test simultaneous claims, controller termination, unconfirmed cancellations, and stale receipts before integration with real workers. Keep any application of reviewed changes separately authorised.

No provider integrations, credentials, real repository paths, subprocesses or network activity are included.
