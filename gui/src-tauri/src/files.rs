use std::path::Path;
use std::{fs, io};

// writes a second file and renames it, so a crash can't leave half a file
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let new_file = path.with_extension("new");
    fs::write(&new_file, text)?;
    return fs::rename(new_file, path);
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::path::PathBuf;

    // a directory that does not exist yet and is removed at the end of the test
    pub struct TestDir(pub PathBuf);

    impl TestDir {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("spt-gui-{}-{}", name, std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            return TestDir(dir);
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
