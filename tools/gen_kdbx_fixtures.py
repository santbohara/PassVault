#!/usr/bin/env python3
"""Generates the KeePass (KDBX) fixture files used by `crates/vault-import`'s tests.

The files are written by pykeepass, a KeePass implementation that shares no code with the Rust `keepass`
crate the importer uses, so a test that opens one is a real cross-implementation check rather than the
library agreeing with itself.

    python3 -m venv venv && venv/bin/pip install pykeepass==4.2.0
    venv/bin/python tools/gen_kdbx_fixtures.py crates/vault-import/tests/fixtures

Every fixture uses throw-away test credentials (see PASSWORD below) and fake data. The key-derivation
settings are deliberately light so that tests run quickly; real files are usually much heavier.

pykeepass can only create KDBX 4 files through its public API. The KDBX 3.1 fixture is therefore built
from the same content by re-encoding it with pykeepass's own KDBX 3 definitions (AES-KDF, Salsa20, ISO
timestamps, attachments in `Meta/Binaries`), and is read back with pykeepass before it is written out.
"""

import base64
import datetime as dt
import gzip
import hashlib
import io
import os
import sys
from xml.sax.saxutils import escape

from construct import Container
from lxml import etree
from pykeepass import PyKeePass, create_database
from pykeepass.kdbx_parsing import KDBX

PASSWORD = "fixture-password"
# "e" followed by a combining acute accent (decomposed), then a precomposed "\u00e9", then a symbol whose
# compatibility form differs: normalising this string in any way (NFC, NFD, NFKC, NFKD) changes its bytes.
UNICODE_PASSWORD = "cafe\u0301-\u00e9-\u2460"
KEYFILE_NAME = "fixture.key"
XML_KEYFILE_NAME = "fixture.keyx"

UTC = dt.timezone.utc
OTP_GITHUB = (
    "otpauth://totp/GitHub:octocat?secret=JBSWY3DPEHPK3PXP&issuer=GitHub"
    "&algorithm=SHA256&digits=8&period=60"
)
# "12345678901234567890" and "12345678901234567890123456789012" (the RFC 6238 test secrets), in base32.
RFC_SHA1_SECRET_B32 = base64.b32encode(b"12345678901234567890").decode()
RFC_SHA256_SECRET_B32 = base64.b32encode(b"12345678901234567890123456789012").decode()
ARGON2D = bytes.fromhex("EF636DDF8C29444B91F7A9A403E30A0C")
ARGON2ID = bytes.fromhex("9E298B1956DB4773B23DFC3EC6F0A1E6")

ATTACHMENT_TEXT = b"hello attachment\n"
ATTACHMENT_BLOB = bytes(range(256))


def at(*parts):
    return dt.datetime(*parts, tzinfo=UTC)


def set_times(item, created, modified, accessed=None):
    item.ctime = created
    item.mtime = modified
    item.atime = accessed or modified


def lighten_kdf(kp, argon2id=False):
    """Use small Argon2 settings so that tests are fast."""
    params = kp.kdbx.header.value.dynamic_header.kdf_parameters.data.dict
    params["M"].value = 8 * 1024 * 1024  # bytes
    params["I"].value = 2
    params["P"].value = 2
    if argon2id:
        params["$UUID"].value = ARGON2ID


def populate(kp):
    """Fills a database with the content every test file shares. Returns the entries by name."""
    root = kp.root_group
    email = kp.add_group(root, "Email", notes="mail accounts")
    work = kp.add_group(email, "Work")
    banking = kp.add_group(root, "Banking")
    made = {}

    github = kp.add_entry(
        root,
        "GitHub",
        "octocat",
        "gh-p@ss/1 ünï",
        url="https://github.com",
        notes="line one\nline two — ünïcode ✓",
        tags=["dev", "Work"],
        otp=OTP_GITHUB,
        expiry_time=at(2031, 1, 1, 0, 0, 0),
    )
    github.set_custom_property("Recovery codes", "AAAA-BBBB", protect=True)
    github.set_custom_property("Account ID", "12345", protect=False)
    github.autotype_sequence = "{USERNAME}{TAB}{PASSWORD}{ENTER}"
    set_times(github, at(2020, 1, 1, 10, 0, 0), at(2020, 5, 5, 12, 0, 0), at(2024, 1, 1, 0, 0, 0))
    made["github"] = github

    made["mail"] = kp.add_entry(work, "Mail", "me@example.com", "mail-pw", notes="")
    set_times(made["mail"], at(2019, 3, 3, 3, 3, 3), at(2019, 3, 3, 3, 3, 3))

    # Bank: the password changes twice. The history holds the two earlier states.
    bank = kp.add_entry(banking, "Bank", "customer-1", "old-1", url="https://bank.example")
    set_times(bank, at(2020, 1, 1, 10, 0, 0), at(2020, 1, 1, 10, 0, 0))
    bank.save_history()
    bank.password = "old-2"
    set_times(bank, at(2020, 1, 1, 10, 0, 0), at(2021, 2, 3, 4, 5, 6))
    bank.save_history()
    bank.password = "current-3"
    set_times(bank, at(2020, 1, 1, 10, 0, 0), at(2022, 3, 4, 5, 6, 7))
    made["bank"] = bank

    # Forum: only the title ever changed, so the password is as old as the entry.
    forum = kp.add_entry(root, "Forum", "poster", "forum-pw")
    set_times(forum, at(2020, 2, 2, 2, 2, 2), at(2020, 2, 2, 2, 2, 2))
    forum.save_history()
    forum.title = "Forum (renamed)"
    set_times(forum, at(2020, 2, 2, 2, 2, 2), at(2021, 6, 6, 6, 6, 6))
    made["forum"] = forum

    # Router: password changed, then only the title.
    router = kp.add_entry(root, "Router", "admin", "r1")
    set_times(router, at(2020, 6, 1, 0, 0, 0), at(2020, 6, 1, 0, 0, 0))
    router.save_history()
    router.password = "r2"
    set_times(router, at(2020, 6, 1, 0, 0, 0), at(2020, 7, 1, 0, 0, 0))
    router.save_history()
    router.title = "Home router"
    set_times(router, at(2020, 6, 1, 0, 0, 0), at(2020, 8, 1, 0, 0, 0))
    made["router"] = router

    # Legacy KeePass TOTP plug-in fields (TrayTOTP).
    tray = kp.add_entry(root, "TrayTOTP", "t", "t-pw")
    tray.set_custom_property("TimeOtp-Secret-Base32", RFC_SHA256_SECRET_B32, protect=True)
    tray.set_custom_property("TimeOtp-Length", "8")
    tray.set_custom_property("TimeOtp-Period", "30")
    tray.set_custom_property("TimeOtp-Algorithm", "HMAC-SHA-256")
    made["tray"] = tray

    # One-time-password fields PassVault cannot use must survive as ordinary custom fields.
    odd = kp.add_entry(root, "Odd OTP", "o", "o-pw", otp="not a uri")
    steam = kp.add_entry(
        root, "Steam", "s", "s-pw", otp="otpauth://totp/Steam:s?secret=JBSWY3DPEHPK3PXP&encoder=steam"
    )
    made["odd"], made["steam"] = odd, steam

    # Empty title, and two entries with the same title in one group.
    kp.add_entry(root, "", "no-title-user", "x")
    kp.add_entry(root, "Twin", "twin-a", "a", force_creation=True)
    kp.add_entry(root, "Twin", "twin-b", "b", force_creation=True)

    # Attachments (added by the caller, because KDBX 3 and 4 store them differently).
    made["docs"] = kp.add_entry(root, "Documents", "d", "d-pw")

    # The recycle bin: one entry deleted on its own, and a whole group with an entry inside.
    old = kp.add_entry(root, "Old Account", "gone", "gone-pw")
    kp.trash_entry(old)
    old_group = kp.add_group(root, "Old Group")
    kp.add_entry(old_group, "Old Group Entry", "gg", "gg-pw")
    kp.trash_group(old_group)
    made["old"] = old
    return made


def finish_trash_times(kp, stamp):
    """Gives everything in the recycle bin a known time it was moved there."""
    bin_group = kp.recyclebin_group
    for group in bin_group.subgroups:
        group._element.find("Times/LocationChanged").text = encode_time(kp, stamp)
        for entry in group.entries:
            entry._element.find("Times/LocationChanged").text = encode_time(kp, stamp)
    for entry in bin_group.entries:
        entry._element.find("Times/LocationChanged").text = encode_time(kp, stamp)


def encode_time(kp, value):
    ticks = int((value - dt.datetime(1, 1, 1, tzinfo=UTC)).total_seconds())
    return base64.b64encode(ticks.to_bytes(8, "little")).decode()


def add_v4_attachments(kp, entry):
    text_id = kp.add_binary(ATTACHMENT_TEXT)
    blob_id = kp.add_binary(ATTACHMENT_BLOB)
    entry.add_attachment(text_id, "note.txt")
    entry.add_attachment(blob_id, "blob.bin")


def save_v4(kp, path, keyfile=None):
    kp.save(path)
    check = PyKeePass(path, password=kp.password, keyfile=keyfile)
    return check


def write_v4(directory, name, password=PASSWORD, keyfile=None, cipher="aes256", argon2id=False):
    path = os.path.join(directory, name)
    if os.path.exists(path):
        os.remove(path)
    kp = create_database(path, password=password, keyfile=keyfile)
    lighten_kdf(kp, argon2id=argon2id)
    if cipher != "aes256":
        header = kp.kdbx.header.value.dynamic_header
        header.cipher_id.data = cipher
        header.encryption_iv.data = os.urandom(12)  # ChaCha20 uses a 96-bit nonce
    kp.database_name = "Fixture database"
    made = populate(kp)
    add_v4_attachments(kp, made["docs"])
    finish_trash_times(kp, at(2023, 9, 9, 9, 9, 9))
    kp.save()
    check = PyKeePass(path, password=password, keyfile=keyfile)
    expect_readable(check, path)
    return path


def expect_readable(check, label):
    titles = sorted(e.title or "" for e in check.entries)
    assert "GitHub" in titles and "Bank" in titles, (label, titles)
    github = check.find_entries(title="GitHub", first=True)
    assert github.password == "gh-p@ss/1 ünï", label


# ---- KDBX 3.1 -------------------------------------------------------------------------------------


def v3_time(text):
    """Converts a KDBX 4 time (base64 of the seconds since year 1) to the ISO form KDBX 3 uses."""
    ticks = int.from_bytes(base64.b64decode(text), "little")
    moment = dt.datetime(1, 1, 1, tzinfo=UTC) + dt.timedelta(seconds=ticks)
    return moment.strftime("%Y-%m-%dT%H:%M:%SZ")


def to_v3_xml(kp, docs_entry_uuid):
    """Rewrites a populated KDBX 4 document tree in KDBX 3 conventions."""
    tree = kp.tree
    root = tree.getroot()
    for element in root.iter():
        if element.getparent() is not None and element.getparent().tag == "Times" and element.text:
            if element.tag in ("CreationTime", "LastModificationTime", "LastAccessTime", "ExpiryTime", "LocationChanged"):
                element.text = v3_time(element.text)
    meta = root.find("Meta")
    for element in list(meta):
        if element.tag.endswith("Changed") and element.text:
            try:
                element.text = v3_time(element.text)
            except Exception:
                pass

    # Attachments live in Meta/Binaries, gzip-compressed, and are referenced by position.
    binaries = meta.find("Binaries")
    if binaries is None:
        binaries = etree.SubElement(meta, "Binaries")
    entry = None
    for candidate in root.iter("Entry"):
        if candidate.findtext("UUID") == docs_entry_uuid:
            entry = candidate
    assert entry is not None
    for index, (name, data) in enumerate([("note.txt", ATTACHMENT_TEXT), ("blob.bin", ATTACHMENT_BLOB)]):
        binary = etree.SubElement(binaries, "Binary", ID=str(index), Compressed="True")
        binary.text = base64.b64encode(gzip.compress(data)).decode()
        reference = etree.SubElement(entry, "Binary")
        etree.SubElement(reference, "Key").text = name
        etree.SubElement(reference, "Value", Ref=str(index))
    # `History` must stay the last child of an entry.
    history = entry.find("History")
    if history is not None:
        entry.remove(history)
        entry.append(history)
    return tree


def v3_header_length(data):
    """Length of a KDBX 3 header: signature, version, then (id, 2-byte length, data) fields up to id 0."""
    position = 12
    while True:
        field_id = data[position]
        length = int.from_bytes(data[position + 1 : position + 3], "little")
        position += 3 + length
        if field_id == 0:
            return position


def build_v3(xml_tree, dynamic, header, password):
    document = Container(
        header=Container(value=header),
        body=Container(payload=Container(cred_check=dynamic.stream_start_bytes.data, xml=xml_tree)),
    )
    buffer = io.BytesIO()
    KDBX.build_stream(document, buffer, password=password, keyfile=None, transformed_key=None, decrypt=True)
    return buffer.getvalue()


def write_v3(directory, name, password=PASSWORD, header_hash=True):
    """Writes a KDBX 3.1 file. KeePass stores a SHA-256 of the header in `Meta/HeaderHash`, the only thing
    that protects a KDBX 3 header from silent damage; `header_hash=False` leaves it out, as some writers do
    (pykeepass among them)."""
    scratch = os.path.join(directory, ".scratch-v4.kdbx")
    kp = create_database(scratch, password=password)
    kp.database_name = "Fixture database"
    made = populate(kp)
    finish_trash_times(kp, at(2023, 9, 9, 9, 9, 9))
    xml_tree = to_v3_xml(kp, base64.b64encode(made["docs"].uuid.bytes).decode())

    def item(id_, data):
        return Container(id=id_, data=data)

    dynamic = Container(
        cipher_id=item("cipher_id", "aes256"),
        compression_flags=item("compression_flags", Container(compression=True)),
        master_seed=item("master_seed", os.urandom(32)),
        transform_seed=item("transform_seed", os.urandom(32)),
        transform_rounds=item("transform_rounds", 6000),
        encryption_iv=item("encryption_iv", os.urandom(16)),
        protected_stream_key=item("protected_stream_key", os.urandom(32)),
        stream_start_bytes=item("stream_start_bytes", os.urandom(32)),
        protected_stream_id=item("protected_stream_id", "salsa20"),
        end=item("end", b"\r\n\r\n"),
    )
    header = Container(
        sig1=b"\x03\xd9\xa2\x9a",
        sig2=b"\x67\xfb\x4b\xb5",
        sig_check=None,
        minor_version=1,
        major_version=3,
        dynamic_header=dynamic,
    )

    if header_hash:
        meta = xml_tree.getroot().find("Meta")
        element = etree.Element("HeaderHash")
        element.text = base64.b64encode(bytes(32)).decode()  # a placeholder of the right length
        meta.insert(1, element)  # KeePass writes it right after <Generator>
    data = build_v3(xml_tree, dynamic, header, password)
    if header_hash:
        length = v3_header_length(data)
        element.text = base64.b64encode(hashlib.sha256(data[:length]).digest()).decode()
        again = build_v3(xml_tree, dynamic, header, password)
        assert again[:length] == data[:length], "the header must not change between builds"
        data = again

    path = os.path.join(directory, name)
    with open(path, "wb") as handle:
        handle.write(data)
    os.remove(scratch)

    check = PyKeePass(path, password=password)
    assert check.version == (3, 1), check.version
    expect_readable(check, path)
    docs = check.find_entries(title="Documents", first=True)
    assert {a.filename: a.data for a in docs.attachments} == {
        "note.txt": ATTACHMENT_TEXT,
        "blob.bin": ATTACHMENT_BLOB,
    }
    stored = check.tree.getroot().find("Meta/HeaderHash")
    assert (stored is not None) == header_hash
    return path


# ---- key files --------------------------------------------------------------------------------------


def write_keyfiles(directory):
    # A "bare" key file: any bytes at all; KeePass uses their SHA-256.
    bare = os.path.join(directory, KEYFILE_NAME)
    with open(bare, "wb") as handle:
        handle.write(b"PassVault test key file. Not a secret.\n" * 3)
    # An XML (version 2.0) key file holding 32 bytes of key material and a check value.
    material = bytes(range(32, 64))
    check = hashlib.sha256(material).digest()[:4].hex().upper()
    spaced = " ".join(material.hex().upper()[i : i + 8] for i in range(0, 64, 8))
    xml = (
        '<?xml version="1.0" encoding="utf-8"?>\n<KeyFile>\n\t<Meta>\n\t\t<Version>2.0</Version>\n\t</Meta>\n'
        f'\t<Key>\n\t\t<Data Hash="{check}">{escape(spaced)}</Data>\n\t</Key>\n</KeyFile>\n'
    )
    with open(os.path.join(directory, XML_KEYFILE_NAME), "w", encoding="utf-8") as handle:
        handle.write(xml)
    return bare, os.path.join(directory, XML_KEYFILE_NAME)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    directory = sys.argv[1]
    os.makedirs(directory, exist_ok=True)
    bare, xml_key = write_keyfiles(directory)

    written = [
        write_v4(directory, "basic-v4.kdbx"),
        write_v4(directory, "chacha-argon2id-v4.kdbx", cipher="chacha20", argon2id=True),
        write_v4(directory, "password-and-keyfile-v4.kdbx", keyfile=bare),
        write_v4(directory, "keyfile-only-v4.kdbx", password=None, keyfile=xml_key),
        write_v4(directory, "unicode-password-v4.kdbx", password=UNICODE_PASSWORD),
        write_v3(directory, "basic-v3.kdbx"),
        write_v3(directory, "v3-without-header-hash.kdbx", header_hash=False),
    ]
    for path in written:
        print(f"{os.path.getsize(path):>8}  {os.path.basename(path)}")


if __name__ == "__main__":
    main()
