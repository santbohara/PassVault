//! Hard limits on the size of a vault and its parts.
//!
//! They exist so that a corrupt or hostile payload (for example from an imported file) can never make
//! the program allocate without bound, and so the data model has predictable worst cases. They are far
//! above what any real vault needs.

/// Largest decrypted payload that will be decoded (256 MiB).
pub const MAX_PLAINTEXT_LEN: usize = 256 << 20;
/// Most entries in one vault.
pub const MAX_ENTRIES: usize = 200_000;
/// Most groups in one vault.
pub const MAX_GROUPS: usize = 20_000;
/// Deepest group nesting, counting the root as depth 1.
pub const MAX_GROUP_DEPTH: usize = 32;
/// Longest name (vault, group, entry title, custom-field name, attachment name), in bytes.
pub const MAX_NAME_LEN: usize = 1024;
/// Longest username, password, URL or custom-field value, in bytes.
pub const MAX_FIELD_LEN: usize = 64 * 1024;
/// Longest notes text, in bytes.
pub const MAX_NOTES_LEN: usize = 1 << 20;
/// Most tags on one entry.
pub const MAX_TAGS: usize = 64;
/// Longest tag, in bytes.
pub const MAX_TAG_LEN: usize = 64;
/// Most custom fields on one entry.
pub const MAX_CUSTOM_FIELDS: usize = 128;
/// Most history versions kept per entry, whatever the setting says.
pub const MAX_HISTORY: usize = 100;
/// Most attachments on one entry.
pub const MAX_ATTACHMENTS: usize = 64;
/// Largest single attachment (10 MiB).
pub const MAX_ATTACHMENT_LEN: usize = 10 << 20;
/// Highest colour palette index an entry may use (the palette has 16 slots, 0 to 15).
pub const MAX_COLOR_INDEX: u8 = 15;
