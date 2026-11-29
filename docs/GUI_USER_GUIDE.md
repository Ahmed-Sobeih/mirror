# Mirror V1.1 user guide

Mirror runs locally in Ubuntu WSL and opens in your Windows browser. The GUI
operates the same experimental V1 network, node stores, and encrypted wallets
as the CLI. The launcher keeps application files and data in the locations you
choose. The GUI displays MRY as experimental test currency.

## Install on Windows

1. Use the x86-64 Ubuntu WSL distribution and Linux account that already hold
   your Mirror network. Python 3.10 or newer is required inside Ubuntu. The
   bundled tools target Linux x86-64 with glibc 2.34 or newer. Ubuntu 22.04
   and 24.04 are suitable choices. The package requires Windows-to-WSL
   localhost forwarding.
2. Open the latest successful GUI package artifact in the
   [development PR checks](https://github.com/Ahmed-Sobeih/mirror/pull/1/checks).
   Extract the artifact wrapper if GitHub adds one. Verify the release ZIP
   against its adjacent `.zip.sha256` file with a trusted checksum tool, or
   use `Get-FileHash -Algorithm SHA256` in PowerShell and compare all 64 hex
   characters. Then extract the release ZIP, for example to `E:\Mirror GUI`.
3. Double-click **Launch Mirror.cmd**. The launcher checks the extracted files,
   copies the bundled executables into the GUI's private WSL runtime folder,
   and opens the local session in your default Windows browser. Keep the
   launcher window available. If browser launch requires a fallback, copy the
   one-use address displayed in that window into the browser.
4. The launcher defaults to the WSL distro named `Ubuntu` and its default
   Linux account. If your distro or account differs, set Windows user
   environment variables `MIRROR_WSL_DISTRO` and `MIRROR_WSL_USER` before
   launching. Use `mirror` for the founder’s Linux account when it is
   different from the distro default.

An active GUI owns its application workspace. If a second launcher reports that
Mirror is already running, return to the existing browser session. Use
**Settings → Shut down Mirror** before starting a new session. Stop any
terminal-managed nodes using their original controls.

### Open the founder’s existing setup

1. In **Network**, choose **Open existing network** and enter
   `~/mirror-networks/personal-test`. If prompted, choose the folder containing
   the public `manifest.mnm2` and `genesis.mrb2` pair. Confirm both displayed
   pins against your trusted local records. Review and select the private
   registry folder if discovery offers a different location.
2. The GUI recognizes common root and nested node layouts. Review the node
   configuration before starting it. Set producer and follower ports to 7441
   and 7442 if those match your existing configuration. A follower can use
   `127.0.0.1:7441` as a known peer. Use **Add local node** with **Existing
   node folder** to link a compatible stopped folder missed by discovery.
3. In **Wallet**, choose a detected file or **Open wallet** and enter its
   Linux path and existing password. Wallet selection and network selection
   are available at the top of each page. The short name is local to the GUI.
4. Start the producer, then the follower from **Network**. Each node shows a
   verified tip, height, and sync indication. **Home** shows live supply and
   balance from the selected network. A stopped-node snapshot is identified
   separately. Use the operator wallet only in the operator or backup forms.

Opening an existing stopped fixture reads its selected state against the pins.
The GUI creates its own settings beside its runtime, outside the network folder.
A failed discovery leaves the existing network available to the original CLI.

## Wallet and mining

- **Wallet → Create wallet** makes a fresh encrypted file. The default
  location appears in **Settings**. **Open wallet** links an existing file
  and checks its password. **Receive MRY** displays its address for copying.
- To send, choose a wallet, enter the recipient and decimal MRY amount, and
  review the exact MRY and Nusa amount before signing. The selected producer
  supplies the confirmed balance, sequence, and block anchor. The transfer
  appears in your local activity as **Awaiting operator** after signing.
- An eligible participant opens **Mining** and signs a mining request
  for the current producer tip. In **Operator**, open the protected queue
  with the pinned operator wallet, select **Authorize block**, choose the
  miner request and any desired transfers, and authorize with the operator
  password. The producer computes the proof when that authorized batch is
  submitted. Use one explicit request per block. A request tied to an
  earlier parent needs a new signature.
- Local activity distinguishes queued, submitted, confirmed, failed, expired
  and reorganized operations. Confirmations come from exact signed bytes found
  in validated chain history. Recent tracked activity belongs to the unlocked
  wallet. External wallet transfers contribute to live balance. The GUI does
  not reconstruct their transaction history.
- **Back up wallet** authenticates the encrypted file and writes a new copy.
  **Restore wallet** verifies the password before writing a new file. Keep
  the backup and password under your control. Existing destinations are
  refused. Wallet backups retain their original encryption.

## Ant’s Kiss and registry administration

Use **Ant’s Kiss → Open private inbox** with the selected wallet password
to see your identity, city, standing, reputation, periodic review, suspension,
and assignments at the current registry checkpoint. Keep private data off
shared screens. **Lock private views** clears the browser’s private views and
local activity authorization.

1. Select **Apply for registration** or **Update city**, enter the city code,
   then sign. An accommodation can be requested during application.
2. An assigned reviewer opens their own inbox and follows the supervised
   meeting instructions. Choose **Supports**, **Contradicts**, or
   **Inconclusive**. When the existing assignment permits it, attach the
   standardized V1 JSON capture. The private result is signed by the selected
   reviewer and awaits operator processing.
3. The operator selects **Process registry requests**, selects the miner’s
   signed request and the desired applications, city updates or verifier
   results, then authorizes the batch. The Rust registry performs assignment,
   duplicate checking, and adjudication under the existing rules. An empty
   signed request list runs due scheduling. **Request re-verification** sends
   a signed participant request through this same queue.
4. The approved operator can retrieve a private summary of unresolved cases
   and cases with insufficient independent local reviewers. Pending cases
   stay visible until the existing verification process resolves them. The
   operator coordinates meetings and the protected evidence review privately.

To create a fresh network, first link three separate wallets. Use **Create
network** with the operator key and two bootstrap wallets. Supply the two
supervised seed captures using the V1 import schema, or explicitly choose
**Use disposable synthetic captures** in a fresh test folder. Start the
producer and choose **Operator → Initialize private registry** with the
matching operator wallet. The fresh GUI root retains its private bootstrap
capture file for initialization. An independently created fresh network can
supply that file in the initialization form. The default review interval is
180 days. Activation uses the existing bootstrap authorization. After
activation, participants request mining through their private wallets.

See [the V1 operator guide](EXPERIMENTAL_V1.md) for the capture format,
matching thresholds, direct CLI recovery, and verification policy. The GUI
uses file import. It does not capture fingerprints or ECG from sensors.

## Full-network backup, restore and shutdown

- **Settings → Back up network** authenticates the pinned operator and stops
  GUI-managed nodes on that network. Stop any externally managed nodes first.
  Mirror validates the stopped chains and holds their control and store locks
  during the copy. The archive includes the selected network folder, including
  any registry or wallet files inside it. The GUI verifies ZIP integrity and
  writes a SHA-256 sidecar. The archive contains private plaintext wherever
  the original folder did. Store it under an authorized account on encrypted
  storage. The checksum detects changes and supplies no encryption.
- The backup destination appears in **Settings**. The default is the
  existing owner-only `~/mirror-backups` when available. Otherwise the GUI
  uses a private folder in its application workspace and preserves the
  permissions of the original folder.
- Back up any wallet outside the network through **Wallet**. GUI settings,
  locally tracked activity, and the app’s signed outbox live in the
  application data folder. Keep that separate folder private.
- **Restore network** checks the known archive and sidecars and requires the
  original operator wallet. Choose a new Linux folder. Open the restored
  folder from **Network**, review the pins, and configure unused ports before
  starting a second copy. The original directory remains available.
- **Settings → Shut down Mirror** stops its managed nodes cleanly and exits
  the local service. When the app reports that a node needs CLI recovery,
  retain the affected files and use the existing documented V1 recovery
  procedure for that network.
- To uninstall, shut down the GUI and remove the extracted package folder.
  Optionally remove the archived executables under the GUI’s `runtime`
  subfolder. Keep the rest of the application data folder if you want to
  preserve its settings, encrypted wallets, and queued requests. Leave
  the original network and backup locations available for the CLI.

## Manual Windows acceptance

Run this procedure with a fresh disposable network before a separately
approved test on the founder's persistent network.

1. Verify the ZIP and extract it to a path containing a space on drive E.
   Double-click the launcher and confirm that the browser opens at
   `http://127.0.0.1:7488`. Reload the page and check that the session works.
2. Switch themes, navigate using Tab and Enter, and confirm that the
   application is usable in a narrow window.
3. Create an operator wallet and two seed wallets, then create a disposable
   synthetic network. Start the producer and a local follower. Confirm both
   tips match.
4. Initialize the private registry, sign a mining request, authorize a
   transfer, and verify that both nodes confirm it. Check an incorrect
   wallet password and a refused oversized transfer.
5. Exercise an encrypted wallet backup and restore, then perform a full
   network backup. Verify that it stops both nodes, produces the checksum,
   and restores into a different folder. Shut the service down and
   double-click the launcher again to check that the same workspace opens.
6. After explicit approval, open the founder’s folder using the procedure
   above. Compare the trusted pins, two stopped node tips, wallet address,
   confirmed balance and private registry view to the known CLI results.
   Accept runtime writes only for the operations you deliberately perform.

## Reproduce the Linux package

Build from the selected development revision on x86-64 Linux or WSL with
Rust 1.98.0:

```sh
cargo +1.98.0 build --release --locked -p mirror-node --bin mirror-v1 --bin mirror-wallet
python3 tools/package_gui.py --out /path/to/new/package-directory
```

Run the unpackaged app for Linux testing with
`python3 gui/serve.py --bin-dir target/release`. The workspace and backup
locations can be set at startup with the options in `gui/serve.py --help`.
