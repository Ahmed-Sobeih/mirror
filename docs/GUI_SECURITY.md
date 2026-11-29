# Mirror V1.1 architecture and security

## Boundaries

The application consists of static HTML, CSS, and JavaScript, a Python
standard-library HTTP service, and the existing Linux Rust tools.
The GUI has no cloud dependency, remote scripts, remote fonts, or analytics.

The service invokes a fixed list of Rust command argument shapes with
`subprocess` and no shell. Path operations use allowed local Linux roots.
Passwords pass through protected stdin for one command. The browser clears
the password inputs on submission. The service keeps no password in its
workspace files, URLs or logs. Transient copies can exist in browser and
process memory while an operation runs. Keep the operating system and
browser session under your control.

Network pins come from a deliberately chosen trusted local bundle and are
shown for confirmation. All peer histories still pass through Rust’s
existing validators with those pins. A read-only Rust projection reports
balances, exact signed-operation confirmations and the latest accepted
reward. The GUI represents Nusa as integers and receives money values as
decimal strings. Its activity store records only workflow evidence from
operations submitted through the local app. The registry and chain retain
all consensus, duplicate detection, verifier standing and reward rules.

## Browser authorization

The HTTP server binds to `127.0.0.1`. The startup address carries a
short-lived one-use bootstrap capability in a URL fragment. The browser
removes the fragment before making a request. Keep the initial launcher
output private. The server issues a session cookie with HttpOnly and
SameSite Strict attributes. Mutation and read RPCs require the exact Host,
the exact same-origin Origin, a valid session and a per-session CSRF
header. Request bodies have a size cap. Cross-origin fetch and framing
are blocked by headers and the browser content policy. API results and
assets use no-store responses. The sole browser-persisted setting is
appearance.

The local GUI session represents the OS account using Mirror. Individual
wallets require their actual password to sign, unlock activity or request
private inbox material. Operator overview, decisions, registry linking and
archives require the actual pinned operator key and its password. Status
routes expose public chain evidence and local activity scoped to the
unlocked wallet. Raw registry snapshots, private receipts and wallet
files have no HTTP download route. The shared browser session stays under
the account owner's control. Lock private views when sharing the screen.

DNS rebinding protection uses exact Host checks with a numeric loopback
origin. The daemon’s listener also defaults to loopback. You can configure
numeric peers explicitly, so the underlying public history protocol may
connect to other hosts that you select. Peer addresses and public chain
metadata should be treated as public. The browser WSL link relies on
localhost forwarding and does not require a public endpoint.

## Files, processes and recovery

Workspace files are private to the local Linux account. Temporary private
inputs are created owner-only and disposed of after their command. Signed
requests awaiting action are kept in a protected local outbox. Authenticated
inbox results are held in browser memory and cleared when the observed
checkpoint changes, the network or wallet changes, or private views lock.
The profile remains an experiment with an operator that can access private
registry plaintext and controls the attestation key. Reward amounts can
reveal standing through public payout linkage.

Node startup validates the stopped state and uses the inherited Rust
control and store ownership locks. The GUI tracks and gracefully stops
only its own child processes. It does not signal independently managed
nodes. Node logs are projected through a small public event allowlist.
Confirmed operations are checked against the producer’s validated canonical
history. No implicit transaction retry follows a refusal, reorganization
or stale authorization.

Full-network backup authenticates the operator, stops managed nodes
and holds exclusive directory locks while copying. The service refuses
symlinks, hard links and special archive members, and applies size and
entry limits. Restore checks the archive before creating a fresh destination
and validates the selected local network bundle before it can be opened.
The whole network folder is plaintext in the archive. Protect the
directory, SHA-256 sidecar and operator association record with the same
filesystem and backup controls. Encrypted wallet copies separately retain
V1 encryption. Filesystem checks assume an authorized OS owner and trusted
local directory namespace. They do not defend against another process with
the same account's privileges.

A failed provider, disconnected node or recovery-required store can leave
an operation without confirmed evidence. The user can inspect its state
and use the existing CLI recovery if needed. Live producer activity takes
precedence over a stopped-node snapshot. Ownership and compatibility
checks are tied to the Linux directories and preserve the V1 file formats.
