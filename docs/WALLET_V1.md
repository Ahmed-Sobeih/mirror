# Experimental V1 wallet design

The wallet is a local Ed25519 signer. It creates a fresh key using operating
system randomness. Each file protects one seed with Argon2id v19 (19 MiB, two
passes, one lane, 32 byte output) and XChaCha20-Poly1305. The fixed binary version
`MWL1` contains a 16-byte random salt, a 24-byte random nonce, and a 48-byte
authenticated ciphertext and tag. The version, salt and nonce are associated
data. Stored files deliberately use this one set of bounded parameters.

The Linux CLI receives one password through redirected stdin. Use a password
manager that can pipe a high-entropy password or a private input file. Direct
terminal input is rejected to avoid echoing the password. The password is an
8–256 byte sequence with one optional final LF. Key creation, backup and
restore publish a new file with mode 0600 and refuse existing destinations.
Backups preserve the encrypted file after a successful authentication check.
Keep a separate encrypted copy of the backup and retain the password. Loss of
both the seed and backup, or loss of the password, prevents recovery.

File protection assumes a trusted local OS account, directory namespace and
filesystem. Wallets cannot protect against an attacker with equivalent local
permissions, process inspection, malware, or control of the directory at write
time. Memory clearing covers the temporary password, key and seed buffers
managed by the wallet. OS swapping, process dumps and copies made outside that
boundary need separate protection.

Signing only uses explicit local intent. Inputs include the independently
selected V2 config hash, canonical parent anchor and stated valid heights,
account sequence, recipient address, and amount in Nusa. It signs a zero-fee
transfer with the selected wallet key, using the established V2 signing rules.
The resulting LF-terminated lowercase hex record is compatible with
`mirror-node-v2 pool-inspect`. Generating a signature does not establish
admissibility, balance, inclusion, or confirmation. The caller chooses a recent
anchor and obtains the current account sequence from a trusted accepted node.

Wallet keys are local to their intended role. Use separate wallets for operator
authorization and participant funds. Peers receive public chain data without
access to the signing credentials.
