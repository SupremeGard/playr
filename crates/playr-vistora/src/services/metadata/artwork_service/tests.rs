use super::*;

mod cache;
mod fetch;

fn file_name(path: &Path) -> String {
    path.file_name()
        .expect("cache path has a file name")
        .to_string_lossy()
        .into_owned()
}
