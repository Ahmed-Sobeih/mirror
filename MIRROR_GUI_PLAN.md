# Mirror V1.1 GUI plan

The GUI runs as a small Python standard-library service in WSL. A Windows
launcher opens its loopback page in the local browser. The application invokes
the existing Rust wallet, network, node, and verification commands. A few
read-only CLI projections provide verified public confirmations and an
operator-authenticated view of private pending cases. Consensus, storage, and
wallet encodings retain their V1 behavior.

## Work and acceptance

1. Open a trusted local genesis bundle, confirm its pins, discover compatible
   node and wallet paths, and validate both reading and starting an existing
   fixture. Create a fresh two-seed experimental network through the same UI.
2. Link or create encrypted wallets. Use reviewed exact integer amounts and
   password-through-stdin signing. Keep a local outbox and verify inclusion
   against accepted chain history. Exercise incorrect passwords, overspending,
   duplicate submissions, and expiry.
3. Implement Ant's Kiss and Mining as separate participant workflows. Forward
   signed requests to the operator, verify the operator key against the network,
   and publish authorized batches through the existing node. Test enrollment,
   independent reviews, grants, standing, and reward adjustments.
4. Run controlled local nodes, check synchronization, and archive a stopped
   network while holding its storage locks. Verify the archive and restore it
   into a fresh path. Test process and service restart.
5. Test the actual browser workflow, local HTTP protections, and retained Rust
   behavior. Package the launcher, source, Linux tools, and checksums. Record
   Linux evidence and the exact remaining Windows acceptance steps.

Use disposable fixtures during development. The founder's installed network
and wallet files require a separate, explicitly authorized compatibility trial.
