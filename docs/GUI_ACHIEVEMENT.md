# Mirror V1.1 achievement report

Mirror V1.1 delivers a Windows launcher, a local Ubuntu WSL service, and a
responsive, light/dark graphical interface for the existing V1 chain. The
development base is `a590a6484772144ff3eeefdc12af1a09373ee1f3` in PR #1.
The package file `REVISION` and the PR check identify the delivered state.
No consensus or stored-data format changes are needed.

## Verified workflows

- Chromium drove a fresh disposable network with two independent real
  Mirror nodes. Both reached the same validated tip through synchronization.
  The browser used encrypted wallet creation, selection, password refusal,
  backup, restore, exact transfer review, mining request and operator
  approval to submit and follow a real transaction.
- The same run activated the private registry, applied for a third
  controlled identity, retrieved randomized assignments, submitted the two
  independent reviews, confirmed a 10 MRY grant, and showed Strong standing
  and the 5% reward bonus. The latest confirmed adjusted reward was
  105,000 Nusa. The original account balances and grant amounts came from
  validated data.
- The browser initiated an archive, stopped both managed nodes, verified
  the checksum, restored into a fresh path, reopened the restored network
  and recovered the original tip after restarting the GUI.
- Boundary tests cover exact monetary conversion, invalid paths, argument
  validation, same-origin and CSRF enforcement, rebinding refusal,
  credential/role failure, no private file route, stale and duplicate
  submissions, restore traversal, checksum refusal and exclusive node locks.
- A fixture created by the pre-GUI V1 binaries exercises the existing
  network, wallet, and private registry path. It allows byte-checking
  read-only compatibility and demonstrates refusal to back up an externally
  running node.

## Deployment evidence and remaining validation

The Linux application and browser tests use controlled data and disposable
credentials. The existing Rust verification workflow remains the chain
regression gate. The [PR](https://github.com/Ahmed-Sobeih/mirror/pull/1)
records exact-source checks and the downloadable package. The
[user guide](GUI_USER_GUIDE.md) includes installation, recovery and
reproducible packaging commands. The
[security and architecture contract](GUI_SECURITY.md) records the local
operator, browser and filesystem boundaries.

Windows launcher execution and a later founder-approved check of the real
persistent WSL installation remain environment-specific. Follow the manual
acceptance procedure in the user guide. Hardware capture, biometric
accuracy, and an unrestricted network remain outside this software test.
