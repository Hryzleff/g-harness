// Fixed runtime limits. They keep context scans and file reads bounded
// without exposing policy knobs in the UI.

pub const MAX_SCAN_FILES: usize = 200;
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
