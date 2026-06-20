pub mod categories;
pub mod dev_clutter;
pub mod duplicates;
pub mod large_files;

pub use categories::scan_cache_logs;
pub use dev_clutter::scan_dev_clutter;
pub use duplicates::{scan_downloads_duplicates, scan_duplicates};
pub use large_files::scan_large_files;
