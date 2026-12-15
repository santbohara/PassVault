# PassVault file format, version 1

**Status:** draft, pre-1.0. The format may still change before the v1.0.0 release; from v1.0.0 on, any
change that breaks reading existing files requires a new format version.

This document is the specification. `crates/vault-core` implements it, and `tools/gen_vectors.py` is a
second, independent implementation (Python, using libsodium and the reference Argon2 C library) that
generates the known-answer tests in `crates/vault-core/tests/vectors/v1.txt`. If the two disagree, this
document decides which one has a bug.

All integers are **little-endian**. All sizes are in bytes unless stated.

## 1. Overview

A vault is one file: a fixed 120-byte header followed by a single AEAD ciphertext.

```
file = header (120) ‖ ciphertext (payload_len)
       ciphertext = XChaCha20-Poly1305(enc_key, nonce, aad = header, plaintext) ‖ tag (16)
```

There are no optional or variable-length header fields. The whole header is authenticated as
associated data, so changing any bit of the file (header or ciphertext) makes decryption fail.

## 2. Header layout

| Offset | Size | Field         | Value / meaning                                                  |
|-------:|-----:|---------------|------------------------------------------------------------------|
|      0 |    4 | `magic`       | ASCII `PVLT`                                                     |
|      4 |    2 | `version`     | `1`                                                              |
|      6 |    2 | `flags`       | must be `0`                                                      |
|      8 |    1 | `kdf_id`      | `1` = Argon2id, version 1.3 (0x13)                               |
|      9 |    1 | `cipher_id`   | `1` = XChaCha20-Poly1305                                         |
|     10 |    2 | `reserved`    | must be `0`                                                      |
|     12 |    4 | `mem_kib`     | Argon2 memory cost in KiB                                        |
|     16 |    4 | `iterations`  | Argon2 time cost (passes)                                        |
|     20 |    4 | `lanes`       | Argon2 parallelism                                               |
|     24 |   32 | `kdf_salt`    | random; fixed for the life of a master key                       |
|     56 |   32 | `save_salt`   | random; **new on every save**                                    |
|     88 |   24 | `nonce`       | random; **new on every save**                                    |
|    112 |    8 | `payload_len` | length of `ciphertext` including the 16-byte tag                 |

Total: 120 bytes. The ciphertext follows immediately; a file must be exactly `120 + payload_len` long.

### Validation (strict)

A reader must reject the file, before doing any expensive work, if:

- `magic` is wrong (`BadMagic`), or the file is shorter than 120 bytes (`BadLength`);
- `version` is not one it supports (`UnsupportedVersion`);
- `flags` or `reserved` are not zero, or `kdf_id` / `cipher_id` are unknown (`InvalidHeader`);
- the Argon2 parameters are outside the limits below (`KdfParams`);
- `payload_len` is below 16 or above 2^30 (1 GiB), or the file length is not `120 + payload_len`.

Rejecting unknown values rather than ignoring them means an old reader never silently misinterprets a
newer file.

### Argon2 limits

| Parameter    | Minimum            | Maximum        | Default (`STRONG`) |
|--------------|-------------------:|---------------:|-------------------:|
| `mem_kib`    | 65 536 (64 MiB)    | 4 194 304 (4 GiB) | 262 144 (256 MiB) |
| `iterations` | 2                  | 64             | 3                  |
| `lanes`      | 1                  | 16             | 4                  |

The **minimums** are enforced when a file is opened. A file whose header asks for weaker parameters is
refused, so an attacker who can edit the file cannot downgrade the key derivation. The **maximums** keep
a hostile file from requesting unbounded memory or time.

Presets: `BALANCED` 128 MiB / 3 / 4, `STRONG` 256 MiB / 3 / 4, `PARANOID` 1 GiB / 4 / 4.

## 3. Key schedule

```
keyfile_digest = SHA-256( "PVLT/v1/keyfile" ‖ keyfile_bytes )                 (only if a key file is used)

composite      = SHA-256( "PVLT/v1/composite"
                          ‖ u64le(len(password)) ‖ password
                          ‖ flag [‖ keyfile_digest] )                        flag = 0x00 (no key file)
                                                                             or   0x01 (followed by the 32-byte digest)

master_key     = Argon2id( secret = composite, salt = kdf_salt,
                           m = mem_kib, t = iterations, p = lanes, version = 0x13, tag_length = 32 )

enc_key        = HKDF-SHA256( ikm = master_key, salt = save_salt,
                              info = "PVLT/v1/payload-key", length = 32 )
```

Notes:

- `password` is the raw byte string given to the core. See *Open items* about text normalisation.
- The length prefix and flag make the composite unambiguous: a password cannot be crafted to collide
  with a (password, key file) pair.
- Argon2 is run **once per unlock** and its result (`master_key`) is kept in memory while the vault is
  unlocked. Saving derives a fresh `enc_key` from it with HKDF, so saves are fast.
- No Argon2 secret (pepper) or associated data is used.

## 4. Encryption

```
aad        = the 120 header bytes exactly as written to the file
ciphertext = XChaCha20-Poly1305-Encrypt( key = enc_key, nonce = nonce, aad = aad, plaintext )
```

On **every save**, a new `save_salt` (32 bytes) and `nonce` (24 bytes) are drawn from the operating
system's CSPRNG, so every save uses a different `enc_key` **and** a different nonce. A (key, nonce)
pair therefore never repeats, even if the random generator misbehaves for one of the two values.

`payload_len = len(plaintext) + 16`.

## 5. Payload

The plaintext is a single CBOR document (RFC 8949) describing the whole vault. The container in the
earlier sections does not change when the payload model evolves; the payload carries its own `schema`
number, currently `1`.

### Encoding rules

* The top level is a map with text keys. Every struct below is a map with the field names shown.
* Identifiers (`root`, `id`, `group`, `parent`) are 16-byte CBOR byte strings. They are random, and the
  text form `8-4-4-4-12` (lowercase hexadecimal) is for display only.
* Times are signed 64-bit integers, in seconds since 1970-01-01 00:00:00 UTC. The core never reads a
  clock; every time stored is one a caller supplied.
* Secret text (`password`, custom field values) is a CBOR text string. Secret bytes (`data`, TOTP
  `secret`) are byte strings.
* A field whose value is empty (`""`, `[]`, `false`) or absent (`None`) is omitted when writing and
  defaults to that value when reading. Required fields are marked below.
* Reading is strict. These are all errors: an unknown field, a wrong type, a duplicate key, bytes after
  the document, nesting deeper than 16 levels, a `schema` the reader does not know, or any rule below
  being broken. Writing validates first, so the program never saves what it would refuse to open.
* The plaintext may not exceed 256 MiB.

### Vault

| Field | Type | Notes |
| --- | --- | --- |
| `schema` | integer | Required. `1`. |
| `name` | text | Required. Not empty after trimming, at most 1024 bytes. |
| `created_at`, `modified_at` | time | Required. |
| `settings` | Settings | Required. |
| `root` | id | Required. The id of the one group that has no parent. |
| `groups` | array of Group | Required. At most 20,000. |
| `entries` | array of Entry | Required. At most 200,000. |

### Settings

| Field | Type | Default | Notes |
| --- | --- | --- | --- |
| `recycle_bin_retention_days` | integer | 30 | Deleted items older than this may be purged. |
| `history_max_versions` | integer | 10 | At most 100. |

### Group

| Field | Type | Notes |
| --- | --- | --- |
| `id` | id | Required. Unique. |
| `parent` | id | Absent only for the root. Must name an existing group. |
| `name` | text | Required. Not empty after trimming, at most 1024 bytes. |
| `deleted_at` | time | Present when the group is in the recycle bin. |

### Entry

| Field | Type | Notes |
| --- | --- | --- |
| `id` | id | Required. Unique. |
| `group` | id | Required. The group it lives in. |
| `fields` | Fields | Required. |
| `color` | integer | 0 to 15. A palette index, not an RGB value. |
| `favourite` | boolean | |
| `created_at`, `modified_at`, `password_changed_at` | time | Required. |
| `deleted_at` | time | Present when the entry is in the recycle bin. |
| `history` | array of Version | Oldest first. At most 100. |
| `attachments` | array of Attachment | At most 64; names unique. |

### Fields

The user-editable part of an entry. A history version holds one of these.

| Field | Type | Limit |
| --- | --- | --- |
| `title` | text | 1024 bytes (may be empty) |
| `username`, `password`, `url` | text | 64 KiB each |
| `notes` | text | 1 MiB |
| `tags` | array of text | At most 64; each 1 to 64 bytes; unique ignoring case |
| `custom` | array of CustomField | At most 128; names unique |
| `totp` | Totp | |
| `expires_at` | time | |

A CustomField has `name` (1 to 1024 bytes), `value` (64 KiB) and `protected` (boolean; hides the value
in the interface, it does not change how it is stored).

A Totp has `secret` (the raw key bytes, 1 to 1024), `algorithm` (`"sha1"`, `"sha256"` or `"sha512"`;
default `"sha1"`), `digits` (6 to 8; default 6), `period` (seconds, 1 to 3600; default 30), and the
display-only text fields `issuer` and `account` (at most 1024 bytes each).

A Version has `at` (time, required) and `fields` (Fields, required). An Attachment has `name` (1 to 1024
bytes) and `data` (a byte string of at most 10 MiB).

### Integrity rules

Besides the types and limits above, a document is valid only if: group ids are unique; the root exists,
has no parent and is not deleted; every other group has an existing parent and reaches the root, with
at most 32 groups on any path (so no loops); entry ids are unique and every entry's group exists; and
nothing live sits inside something deleted (a live group never has a deleted parent, and a live entry
is never in a deleted group).

### The recycle bin

Deleting marks items instead of moving them: `deleted_at` is set on the group or entry, and nothing
else changes, so restoring only clears the mark. Deleting a group stamps the group and everything
inside it that was still live with the same time. Items that were already deleted keep their own,
earlier time, so restoring the group brings back exactly what was deleted with it and not what had
been deleted separately before. Restoring something inside a deleted group also restores the groups
above it, so that it can be reached.

### Not in the payload

Search indexes, the dirty flag and revision counter are rebuilt or kept in memory only. The payload
holds nothing that is not user data.

## 6. Reading a file

1. Parse and validate the header (section 2). Stop on any error.
2. Compute `composite`, run Argon2id, derive `enc_key` (section 3).
3. Decrypt with the header as associated data.
4. If decryption fails, report **one** generic error: wrong password, wrong or missing key file, and a
   modified or damaged file are deliberately indistinguishable.

## 7. Properties and limits

- **Confidentiality and integrity** of the payload and of the header values, assuming the password (and
  key file, if used) is not guessable and the primitives are sound.
- **No metadata leak** beyond what the header shows: the format version, KDF parameters, and the
  approximate payload size (rounded only by the payload itself; padding is not used in v1).
- **Not key-committing.** XChaCha20-Poly1305 (like all Poly1305-based AEADs) does not guarantee that a
  ciphertext decrypts only under one key. This matters for "partitioning oracle" attacks against
  *online* services that accept many candidate passwords for one attacker-chosen ciphertext. A local
  vault file has no such oracle and every guess costs one Argon2 run, so it is not exploitable here; it
  is recorded so that a future format version can add a key-commitment value if the threat model changes.
- **Rollback is not detected inside the format.** An attacker who can replace the file with an older
  copy of the same vault supplies a perfectly valid file. The application keeps local encrypted
  backups and shows the file's modification time; it does not claim rollback protection.

## 8. Test vectors

`crates/vault-core/tests/vectors/v1.txt` holds a complete worked example (with and without a key file)
at the minimum Argon2 cost: password, key file, every intermediate value (`keyfile_digest`,
`composite`, `master`, `payload_key`) and the final file bytes. All values are test data.

The Rust unit tests recompute every value and compare. To regenerate with the independent
implementation:

```bash
python3 -m venv .venv && .venv/bin/pip install pynacl argon2-cffi
.venv/bin/python tools/gen_vectors.py > crates/vault-core/tests/vectors/v1.txt
```

## 9. Decisions and open items

### Decided in M1

1. **Password text normalisation: Unicode NFKC, then UTF-8.** The typed password is normalised before it
   goes into the key schedule (section 3), so the same password typed on any platform or keyboard layout
   unlocks the same vault. NFKC folds look-alike spellings together: a composed "é" and "e" followed by
   a combining accent, full-width digits from an input method, the "ﬁ" ligature. Nothing else changes:
   case, spaces and punctuation are kept exactly. This is part of the format; changing it would lock
   people out. The raw-byte entry point `Credentials::from_raw` exists for tests and does not
   normalise. Passwords of KeePass databases are not normalised by the importer (see
   `crates/vault-import`), because KeePass hashes the exact bytes.
2. **Key files.** A PassVault vault hashes the whole key file (section 3) and understands no key-file
   format. KeePass key files (XML, 32-byte, 64-hex and arbitrary files) are understood only by the
   KeePass importer, in order to open the source database.

### Still open before v1.0.0

3. **Payload padding.** Whether to pad the plaintext to hide the exact number of entries.
4. **Password-reuse and breach checks** are application features, not format matters, and are not planned
   to touch this document.
