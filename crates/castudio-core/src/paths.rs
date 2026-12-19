use directories::ProjectDirs;
use std::path::PathBuf;

/// Where CAStudio keeps its database and files. `CASTUDIO_DATA_DIR` overrides it; unit tests never use the real
/// folder (each test process gets its own temporary one), so running them cannot touch the user's data.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("CASTUDIO_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if cfg!(test) {
        return std::env::temp_dir().join(format!("castudio-test-{}", std::process::id()));
    }
    if let Some(dirs) = ProjectDirs::from("com", "fathforce", "castudio") {
        dirs.data_dir().to_path_buf()
    } else {
        PathBuf::from(".castudio_data")
    }
}

pub fn db_path() -> PathBuf {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).ok();
    dir.join("castudio.db")
}

pub fn export_dir() -> PathBuf {
    let dir = data_dir().join("exports");
    std::fs::create_dir_all(&dir).ok();
    dir
}
