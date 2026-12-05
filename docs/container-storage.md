# Container storage

Open Developer Storage and choose **Measure local Docker**. StackRinse supports a local Docker Engine on Linux through the conventional Unix socket or the explicitly configured standard per-user rootless socket. Docker must already be running, and the user must already have permission to access that socket. The renderer has one typed measurement command without path, endpoint or command parameters. Measurements remain in the current session. The CLI can save the bounded observation as JSON with `stackrinse containers --json`.

## Endpoint and request

StackRinse never launches the Docker CLI. It accepts the conventional socket spelling or an explicit `DOCKER_HOST=unix:///run/user/<uid>/docker.sock` that matches the effective user. The conventional socket resolves only to known Linux socket locations, including the managed Codex Cloud alias. Other hosts, TLS settings and non-default `DOCKER_CONTEXT` values cause an error before connection. StackRinse does not resolve the CLI's saved context, proxies or Docker configuration. The endpoint displayed in the result comes from this explicit selector.

The client checks the target is a Unix socket, bounds connection time, and compares the endpoint's file identity across connection. The kernel peer credentials must match the socket owner and the local process must report the `dockerd` name through procfs. A root-owned standard socket may also be bound by PID 1 systemd for socket activation. This trusts the operator of the supported local socket and local process metadata. It does not establish cryptographic daemon identity or support forwarding proxies. Hardened procfs settings can prevent verification.

The only API request is `GET /v1.44/system/df`. The client uses HTTP/1.0 with a bounded response, no redirects and no automatic retries. It limits headers to 16 KiB and the body to 4 MiB, checks a 10-second request deadline, and checks cancellation during short I/O waits. Error responses and unused response fields stay out of displayed or exported records. Container commands, mounts, arbitrary labels, configuration, and Docker's private storage paths are outside the reported data.

## Accounting

| Observation | Meaning |
| --- | --- |
| Unique image layers | Docker's daemon-wide `LayersSize`, when reported. An individual image size can include layers shared with other images. |
| Container writable layers | Docker's `SizeRw` for a container. Active, stopped or created, and other states are counted separately. An omitted or negative size remains unreported. |
| Build cache | Records from the connected Engine, including daemon-reported shared and in-use flags where available. External BuildKit stores have their own accounting. |
| Persistent volumes | Docker's reported per-volume usage, which may be absent. The Engine's anonymous-volume marker distinguishes marked volumes. An unmarked volume can be named or have unverified origin. |

The view shows counts and up to 12 largest records per category. It avoids summing the categories because image layers, cache records and other reported sizes can overlap or use different methods. Docker's reported bytes do not establish physical host allocation or recoverable storage. Persistent volumes can contain application data. The integration does not submit observations to project dry runs, history comparison or recovery operations.

## Qualification

The Cloud fixture uses a rootless Docker Engine and two scratch images that share real layers, one active and one stopped container, a writable-layer fixture, named and anonymous volumes, and BuildKit cache records. Hosted Linux CI repeats the fixture. Unit tests use disposable Unix sockets to check the fixed request, non-Engine peer refusal, response limits, cancellation, timeout, duplicate records and omission of sensitive fields. The fixture tests remote environment overrides and uses a real disposable CLI context pointing to SSH to verify that StackRinse independently uses the supported local endpoint. Nothing in the application launches Docker, pulls images, changes permissions or mutates daemon state.

Docker Desktop and Windows named pipes, macOS sockets, rootless sockets in custom locations, external BuildKit endpoints and Docker history are deferred. Each requires its own endpoint and accounting qualification. [Docker system disk usage](https://docs.docker.com/reference/cli/docker/system/df/) · [Docker Engine API](https://docs.docker.com/reference/api/engine/)

## Stage 6 transport and identity review

The Cloud Engine returned the same nonempty ID on two read-only observations of the verified local socket. That evidence covers one running daemon. Restart, data-root cloning, replacement and namespace forwarding were outside the qualification. Endpoint paths alone cannot establish comparability, so container measurements stay session-only.

Docker Desktop uses different transport and lifecycle primitives. The Windows and macOS hosted jobs found no Docker Desktop installation at the standard paths. Windows qualification needs an isolated, running Desktop backend and verified pipe server provenance. macOS qualification needs an isolated, running Desktop backend and verified Unix peer and VM provenance. Stage 6 keeps those endpoints unavailable and retains the qualified Linux Engine path. [Hosted qualification run](https://github.com/KlowzyZ/StackRinse/actions/runs/47519052946) · [Automation scope](automation.md)
